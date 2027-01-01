//! Integration health checks (`architecture/integrations/health-checks`):
//! the hub checks every connected integration's profiles by itself, on a
//! schedule, and hands what it finds broken to the owner's assistant.
//!
//! - **What.** Each profile of a connected, enabled integration, built-in
//!   or the owner's own plugin, of every runtime: a CLI's or a stdio MCP
//!   server's check runs on the machine that keeps its sign-in (the
//!   manifest's `auth.test_args`, the site's own check, or the server's
//!   `initialize` and `tools/list`); a hosted (`remote_mcp`) server's runs
//!   on the hub itself: its sign-in renewed silently where it is due, then
//!   `initialize` and `tools/list` over public HTTPS with no redirect
//!   ([`remote_check`]), which `integration.profile_test` runs too. Never a
//!   locked vault, a profile not checked since its sign-in changed (it is
//!   being set up), an integration paused or disconnected, or a machine
//!   away (that says nothing of the integration).
//! - **Zero writes, zero spend.** A background check reads only. A metered
//!   test (its manifest's `auth.test_metered`: Perplexity's search,
//!   Google Places' autocomplete) is held to its program and required
//!   secrets, and an MCP server's free handshake; a heavy program
//!   ([`HEAVY`]: Blender's headless session) to being found
//!   ([`background_op`]). The member's own `Test connection` still runs
//!   the whole test.
//!   The one thing a node does after it: a helper's shared service left
//!   from before an update is started again, where no session is open in it
//!   (the node's `integrations::helper_service`).
//! - **When.** A local tool (CLI, a machine's permission, a browser
//!   session, a QR link, an extension) every [`LOCAL_EVERY`]; a server
//!   (stdio or hosted MCP, OAuth, a site) every [`SERVER_EVERY`]; one found
//!   broken every [`UNHEALTHY_EVERY`], so a fix made elsewhere is seen and
//!   its open ask answered. Each ±15% by a stable hash of the profile and
//!   its cycle ([`jittered`]), so a restart or a failover checks no herd at
//!   once; [`AT_ONCE`] at a time. One that asked nothing, its token endpoint
//!   left alone for a moment, waits for no interval: it may be made again
//!   just past that ([`WAIT_RETRY_GRACE`]), and is on the first scheduled
//!   pass (every [`TICK`]) from then on, [`RETRY`] past its last try too: as
//!   a rule within a minute or two.
//!   `PILL_INTEGRATION_HEALTH_CHECK_MS` sets one interval for all,
//!   unjittered (tests, live E2E).
//! - **What is kept.** `hub.integration_profile_checked`, as [`classify`]
//!   reads the check: not found is `missing_binary`; a machine's permission
//!   denied is `permission_revoked`; a 401, `invalid_grant` or a session
//!   said to have ended is `expired`; a 5xx, a timeout, a slow keychain,
//!   a locked database or a server that took the sign-in but did not
//!   connect (Outlook IMAP's "authenticated but not connected") is
//!   transient: counted, and `unreachable` only on the second in a row (the
//!   record decides, `reduce::integrations`).
//! - **Who is told.** Never the member directly: once per incident
//!   (`health_incident_epoch` past `health_notified_epoch`), Pill writes to
//!   the owner's assistant (`A2aParty::Hub`) what broke, whether it may be
//!   signed in again by the assistant (a standing approval
//!   `integration.auto_reauth:<id>`), and what it affects (Personal & Home
//!   and open projects, never a sealed one). An open sign-in ask for it, or
//!   one the member dismissed in this incident, holds the message back. The
//!   assistant decides: signs in again where it is allowed and taught, or
//!   raises one plain ask ([`crate::runner::prompt::INTEGRATION_HEALTH_GUIDE`]).
//!   Legacy connections found signed out are told the same way
//!   ([`connection_alert`]).
//!
//! Strictly the leader's: it runs in [`crate::follow`], whose checks under
//! way end with it ([`crate::connections::Detached`]) when a move demotes
//! the hub.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_plugin::integration::{AuthFlow, RuntimeMode};
use pill_proto::assistant::{A2aKind, A2aParty, A2aSend};
use pill_proto::ask::{AnswerValue, Ask, AskState, PartSpec};
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, McpProbe};
use pill_proto::{
    Command, Compartment, Connection, ConnectionBackend, ConnectionId, ConnectionState, HubState, IntegrationCheckedAt, IntegrationConnectionRow, IntegrationPlace, IntegrationProfileChecked,
    IntegrationProfileId, IntegrationProfileRow, Millis, ProfileAuthState, Project, ProjectState, Reach, RuleId, ThreadReach, Workspace, WORKSPACE_KEY,
};
use pill_record::{RecordStore, SqliteStore, StoreError};
use serde_json::{json, Value};
use tokio::sync::{Notify, Semaphore};

use super::{pair_node, plan_probe, Entry, ANSWER_GRACE};
use crate::connections::Detached;
use crate::record::Record;
use crate::way_in::WayIn;

/// Checks under way at once.
pub const AT_ONCE: usize = 6;
/// How often a local tool's profile is checked: a CLI, a machine's
/// permission, a browser session, a QR link, an extension.
pub const LOCAL_EVERY: Duration = Duration::from_secs(15 * 60);
/// How often a server's profile is checked: a stdio or hosted MCP server,
/// an OAuth sign-in, a site.
pub const SERVER_EVERY: Duration = Duration::from_secs(30 * 60);
/// How often a profile found broken is checked again: to see a fix made
/// elsewhere, and answer its open ask.
pub const UNHEALTHY_EVERY: Duration = Duration::from_secs(60 * 60);
/// How far either way a profile's interval is moved by its jitter.
pub const JITTER: f64 = 0.15;
/// How often the schedule is looked at, with no interval set.
pub const TICK: Duration = Duration::from_secs(60);
/// How long a check the machine did not answer waits to be tried again.
pub const RETRY: Duration = Duration::from_secs(60);
/// How long after a token endpoint may be asked again the check that found it
/// left alone ([`Found::Waiting`]) stops being held back. It is made by the
/// first scheduled pass ([`TICK`]) after that, once [`RETRY`] is over too: not
/// at that very moment.
pub const WAIT_RETRY_GRACE: Duration = Duration::from_secs(1);
/// How long a profile whose incident could not be told waits to be tried
/// again (the owner's assistant thread archived, the record busy).
pub const TELL_RETRY: Duration = Duration::from_secs(10 * 60);
/// How long a hosted server is given to renew and list its tools.
pub const REMOTE_WITHIN: Duration = Duration::from_secs(30);
/// The least interval `PILL_INTEGRATION_HEALTH_CHECK_MS` sets.
pub const LEAST_EVERY_MS: u64 = 1_000;

/// Integrations whose test starts a heavy program (a headless Blender
/// session): a background check only finds the program.
pub const HEAVY: &[&str] = &["blender"];

// ------------------------------------------------------------- scheduling

/// A stable 64-bit hash of a profile's key and its cycle (FNV-1a): the
/// same on every hub, so a failover keeps each profile's place.
fn stable_hash(key: &str, cycle: u64) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes().iter().chain(cycle.to_le_bytes().iter()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// `base` moved by up to [`JITTER`] either way, by a stable hash of `key`
/// and `cycle`: the same for one profile in one cycle, spread across them.
pub fn jittered(base: Duration, key: &str, cycle: u64) -> Duration {
    let unit = (stable_hash(key, cycle) % 10_001) as f64 / 10_000.0;
    let factor = 1.0 - JITTER + 2.0 * JITTER * unit;
    Duration::from_millis((base.as_millis() as f64 * factor).round() as u64)
}

/// How often a profile of `entry` in `state` is checked ([`LOCAL_EVERY`],
/// [`SERVER_EVERY`], [`UNHEALTHY_EVERY`]): one not answering lately
/// (`unreachable`, still usable) at its kind's, to see it back soon.
pub fn interval(entry: &Entry, provider: Option<&str>, state: ProfileAuthState) -> Duration {
    if state.unhealthy() && state != ProfileAuthState::Unreachable {
        return UNHEALTHY_EVERY;
    }
    let flow = entry.manifest.way(provider).map(|way| way.flow).ok();
    let server = matches!(entry.manifest.runtime.mode, RuntimeMode::StdioMcp | RuntimeMode::RemoteMcp)
        || matches!(flow, Some(AuthFlow::OauthPkce | AuthFlow::RemoteMcpOauth))
        || super::planning::site_row(entry, provider).is_some();
    if server {
        SERVER_EVERY
    } else {
        LOCAL_EVERY
    }
}

/// Whether a profile is due a check at `now`: its interval (or `every`,
/// set for all and unjittered) since it was last tested, or since it was
/// made when never tested.
pub fn due(entry: &Entry, row: &IntegrationProfileRow, now: Millis, every: Option<Duration>) -> bool {
    let since = row.last_tested_at.unwrap_or(row.created_at);
    let wait = match every {
        Some(every) => every,
        None => {
            let base = interval(entry, entry.provider_of(Some(row)), row.auth_state);
            let cycle = (since.max(0) as u64) / (base.as_millis() as u64).max(1);
            jittered(base, row.id.as_str(), cycle)
        }
    };
    now.saturating_sub(since) >= wait.as_millis() as Millis
}

/// How long a new profile that is not checked yet (`unchecked`) is left to
/// its setup sheet before a background check of its own: one that signed
/// in then heals to `ok`, one that never did reads as signed out (with no
/// incident: it was never good).
pub const UNCHECKED_GRACE: Duration = LOCAL_EVERY;

/// Why a profile is not checked in the background, if it is not: a locked
/// vault, a sign-in being set up (`unchecked`, within [`UNCHECKED_GRACE`]
/// of being made, or while a live sign-in runs for it: `signing_in`), an
/// integration paused or disconnected, or one whose vault is locked.
pub fn skipped(row: &IntegrationProfileRow, connection: Option<&IntegrationConnectionRow>, now: Millis, signing_in: bool) -> Option<&'static str> {
    match row.auth_state {
        ProfileAuthState::Locked => return Some("its vault is locked"),
        ProfileAuthState::Unchecked if signing_in || now.saturating_sub(row.created_at) < UNCHECKED_GRACE.as_millis() as Millis => return Some("its sign-in is being set up"),
        _ => {}
    }
    let Some(connection) = connection else { return Some("its integration is disconnected") };
    if !connection.enabled {
        return Some("its integration is paused");
    }
    if connection.vault_state.is_some_and(|vault| !vault.open_at(now)) {
        return Some("its vault is locked");
    }
    None
}

/// A check as a background check runs it: a metered test (the manifest's
/// `auth.test_metered`) held to its program, required secrets and an MCP server's free
/// handshake; a heavy one ([`HEAVY`]) to its program being found. Nothing
/// that writes, spends or opens a window. Any other as planned.
pub fn background_op(entry: &Entry, op: IntegrationOp) -> IntegrationOp {
    let metered = entry.manifest.auth.test_metered;
    let heavy = HEAVY.contains(&entry.id.as_str());
    if !metered && !heavy {
        return op;
    }
    match op {
        IntegrationOp::Probe { mut run, timeout_ms, http, mcp, .. } => {
            run.argv.clear();
            let mcp = if heavy { None } else { mcp.map(|_| McpProbe { tool: None }) };
            IntegrationOp::Probe { run, timeout_ms, cleanup_args: Vec::new(), http: if heavy { None } else { http }, mcp, expect_json: Default::default() }
        }
        other => other,
    }
}

// ---------------------------------------------------------- classification

/// What one check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Ok,
    Broken {
        state: ProfileAuthState,
        /// It may pass by itself: counted, and `unreachable` only on the
        /// second in a row.
        transient: bool,
        reason: String,
    },
    /// Nothing is said of it (the machine refused the check itself).
    Unknown(String),
    /// Nothing new was asked of it, and nothing is said: its token endpoint is
    /// left alone, or still has a request to answer, until `retry_at`. That
    /// request is no news to this check: made by the time the profile was
    /// last tested, so that test counted it or passed without it (on a token
    /// still good); or it failed, the profile was never tested, and another's
    /// failure (a turn's, a trigger's) is not counted for it.
    Waiting { reason: String, retry_at: Instant },
}

impl Found {
    /// What the record keeps of it, for `profile`.
    pub fn command(&self, profile: &IntegrationProfileId) -> Option<IntegrationProfileChecked> {
        match self {
            Found::Ok => Some(IntegrationProfileChecked::found(profile.clone(), ProfileAuthState::Ok, None)),
            Found::Broken { state, transient, reason } => Some(IntegrationProfileChecked { transient: *transient, ..IntegrationProfileChecked::found(profile.clone(), *state, Some(reason.clone())) }),
            Found::Unknown(_) | Found::Waiting { .. } => None,
        }
    }

    /// Until when a profile whose check kept nothing, ended at `now`, is held
    /// back from another: its interval (`quiet`), or just past the time its
    /// token endpoint is left alone where that is sooner. The next check is
    /// the first scheduled pass's ([`TICK`]) after that, once [`RETRY`] is
    /// over too.
    fn quiet_until(&self, now: Instant, quiet: Duration) -> Instant {
        match self {
            Found::Waiting { retry_at, .. } => (*retry_at + WAIT_RETRY_GRACE).min(now + quiet),
            _ => now + quiet,
        }
    }

    /// [`Found::command`] of a check that began with the profile at `at`:
    /// the record keeps nothing of it where the profile has moved since.
    pub fn command_at(&self, profile: &IntegrationProfileId, at: IntegrationCheckedAt) -> Option<IntegrationProfileChecked> {
        self.command(profile).map(|checked| IntegrationProfileChecked { checked_at: Some(at), ..checked })
    }
}

/// Words a machine's permission was denied with (macOS TCC: Full Disk
/// Access, Automation, Calendars, Reminders, Notes, Messages). TCC's own
/// name is read as a word alone ([`names_tcc`]).
const PERMISSION_DENIED: &[&str] = &[
    "full disk access",
    "operation not permitted",
    "not authorized to send apple events",
    "not allowed to send apple events",
    "-1743",
    "erraeeventnotpermitted",
    "privacy & security",
    "automation permission",
    "access to calendars",
    "access to reminders",
    "access to notes",
    "access to messages",
    "calendar access",
    "reminders access",
    "not been granted",
];

/// Words of a sign-in that ended: confirmed, never a passing outage. A
/// `401` is read as a status alone ([`says_401`]), and `expired` only of a
/// sign-in ([`sign_in_expired`]).
const AUTH_ENDED: &[&str] = &[
    "unauthorized",
    "unauthenticated",
    "invalid_grant",
    "invalid_token",
    "refused the token",
    "not logged in",
    "not signed in",
    "signed out",
    "login required",
    "log in again",
    "sign in again",
    "please log in",
    "please login",
    "reauthenticate",
    "re-authenticate",
    "no credentials",
    "credentials were not found",
    "session is invalid",
    "unlinked",
    "not linked",
    // A paired browser's ([`super::pair_checked`]).
    "no longer paired",
    "not paired yet",
    "gh auth login",
    "security token included in the request is invalid",
    "invalidclienttokenid",
    "unable to locate credentials",
    "invalid api key",
    "authentication failed",
    "authentication required",
    // Flighty's MCP server: "Flighty API rejected authentication/access
    // (401)", with none of HTTP's words beside its 401.
    "rejected authentication",
    // Microsoft Sentinel's MCP server: "Azure credentials not found".
    "credentials not found",
    // Zoho Cliq's helper on a 401: "Zoho Cliq refused the sign-in
    // (oauthtoken_invalid): sign in again in Settings, Integrations".
    "refused the sign-in",
    "oauthtoken_invalid",
    // Shopify's CLI under `--no-input`, its session gone: "Authorization is
    // required to continue, but the current environment does not support
    // interactive prompts."; "No stored app authentication found for …".
    "authorization is required",
    "no stored app authentication",
    // Outlook, a token it refused: IMAP's "NO AUTHENTICATE failed." and
    // SMTP's "535 5.7.3 Authentication unsuccessful".
    "no authenticate failed",
    "5.7.3 authentication unsuccessful",
];

/// What an `expired` is of when it says a sign-in ended: never a
/// certificate.
const SIGN_IN_WORDS: &[&str] = &["token", "session", "login", "log in", "credential", "oauth", "sso", "sign-in", "sign in", "signed in", "auth", "password", "cookie"];

/// A keychain that refused or holds no such item (not one slow to
/// answer): the sign-in is not there to use.
const KEYCHAIN_REFUSED: &[&str] = &["errsecauthfailed", "errsecitemnotfound", "could not be found", "not found", "denied"];

/// Words of a failure that may pass by itself: a 5xx, a timeout, the
/// network (as `gh`, the AWS CLI, Python, Go and Node say it), an app
/// closed (Dia), a slow keychain (Uber), a database held by another
/// (`wacli`'s `sync --follow`).
const TRANSIENT: &[&str] = &[
    "timed out",
    "timeout",
    "time out",
    " 500",
    " 502",
    " 503",
    " 504",
    "answered 5",
    "bad gateway",
    "service unavailable",
    "gateway timeout",
    "internal server error",
    "temporarily unavailable",
    "try again",
    "connection refused",
    "connection reset",
    "connection closed",
    "network is unreachable",
    "network unreachable",
    "could not resolve",
    "error connecting",
    "failed to establish a new connection",
    "no such host",
    "context deadline exceeded",
    "no route to host",
    "fetch failed",
    "getaddrinfo",
    "enotfound",
    "eai_again",
    "is not running",
    "user interaction is not allowed",
    "errsecinteractionnotallowed",
    "dns",
    "econnreset",
    "etimedout",
    "econnrefused",
    "database is locked",
    "database locked",
    "sqlite_busy",
    "busy",
    "did not answer",
    "is away",
    "did not open a session",
    "did not list its tools",
    // Nextcloud's MCP server, its address not resolved or not answering
    // ("could not reach Nextcloud"): never a sign-out (a wrong password
    // says "Authentication failed … (HTTP 401)").
    "could not reach",
    // The node's own site probe ("the site could not be reached: …").
    "could not be reached",
    // No connection at all, as Python's httpx (`ConnectError`), curl and Go
    // say it: the server never saw the sign-in. "cannot connect to host" is
    // aiohttp's.
    "connecterror",
    "cannot connect to host",
    "could not connect",
    "unable to connect",
    "failed to connect",
    // A certificate not verified or a TLS handshake that failed (OpenSSL,
    // Python, Go, Node, curl), in words and as codes: the same, never a
    // sign-out.
    "certificate_verify_failed",
    "certificate verify failed",
    "sslcertverificationerror",
    "self-signed certificate",
    "self signed certificate",
    "self_signed_cert_in_chain",
    "depth_zero_self_signed_cert",
    "err_tls_cert_altname_invalid",
    "cert_has_expired",
    "cert_untrusted",
    "cert_authority_invalid",
    "unable_to_verify_leaf_signature",
    "unable to verify the first certificate",
    "unable to get local issuer certificate",
    "unknown authority",
    // Never "unknown ca" alone: "unknown calendar" holds it.
    "alert unknown ca",
    "tls: unknown ca",
    "unknown certificate authority",
    // rustls's ("invalid peer certificate: UnknownIssuer") and Node's.
    "invalid peer certificate",
    "does not match certificate's altnames",
    "untrusted certificate",
    "ssl certificate problem",
    "tls handshake",
    "ssl handshake",
    "tls: failed to verify certificate",
    "x509: certificate",
    "certificate has expired",
    "certificate is not valid",
    "hostname mismatch",
    "wrong version number",
];

/// Words of a rate limit or a passing block, in lower case: a 403 beside one
/// (Google's `rateLimitExceeded`, "temporarily blocked", "blocked, try again
/// later") refuses the moment, never the sign-in. Never a bare "try again",
/// which a refused key says too ("Check it and try again"); "try again in 5
/// minutes" is read by [`says_wait`].
const RATE_LIMITED: &[&str] = &["rate limit", "ratelimit", "rate-limit", "rate_limit", "too many requests", "try again later", "temporarily"];

/// Whether `said` (in lower case) asks to try again after a time ("try again
/// in 30s", "try again after 10 minutes", "try again shortly"): never "try
/// again in Settings" or "try again in 1Password".
fn says_wait(said: &str) -> bool {
    said.split("try again ").skip(1).any(|after| {
        ["shortly", "soon", "momentarily"].iter().any(|word| after.starts_with(word)) || ["in ", "after "].iter().any(|word| after.strip_prefix(word).is_some_and(starts_with_a_time))
    })
}

/// Whether `text` (in lower case) starts with a length of time ("30s",
/// "1m30s", "5 minute(s)", "a couple of minutes", "the next hour") or a time
/// of day (`10:00`, `2026-12-28t10:00:00z`): an amount, then its unit, with
/// no other word before it ("1password", "your secondary account").
fn starts_with_a_time(text: &str) -> bool {
    const AMOUNTS: &[&str] = &["a", "an", "one", "two", "three", "five", "ten", "few", "couple", "of", "some", "several", "another", "about", "around", "approximately", "at", "least"];
    const UNITS: &[&str] = &[
        "ms", "s", "sec", "secs", "second", "seconds", "m", "min", "mins", "minute", "minutes", "h", "hr", "hrs", "hour", "hours", "d", "day", "days", "moment", "moments", "while", "bit",
    ];
    for word in text.strip_prefix("the next ").unwrap_or(text).split_whitespace() {
        if word.starts_with(|c: char| c.is_ascii_digit()) && word.trim_end_matches(':').contains(':') {
            return true;
        }
        // `1m30s` is `m` and `s`; a number alone has no letters.
        let mut letters = word.split(|c: char| !c.is_alphabetic()).filter(|part| !part.is_empty()).peekable();
        if letters.peek().is_none() || AMOUNTS.contains(&word) {
            continue;
        }
        return letters.all(|part| UNITS.contains(&part));
    }
    false
}

/// Words a server answers with after it took the sign-in: the account is
/// signed in and only the connection behind it failed. Microsoft's IMAP
/// frontends say "User is authenticated but not connected" for a valid
/// XOAUTH2 token on some of their addresses while others (and SMTP) take
/// the same token: a passing outage in any check, the member's own
/// included, never a sign-out, whatever sign-in words stand beside it. Read
/// from a word's start ([`starts_a_word`]): "unauthenticated but not
/// connected" says the opposite.
const SIGNED_IN_NOT_CONNECTED: &[&str] = &["authenticated but not connected"];

/// Whether the byte beside a match is part of the same word.
fn in_word(at: Option<&u8>) -> bool {
    at.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

/// Whether `said` holds `phrase` from a word's start, never inside a longer
/// word.
fn starts_a_word(said: &str, phrase: &str) -> bool {
    said.match_indices(phrase).any(|(at, _)| !in_word(at.checked_sub(1).and_then(|i| said.as_bytes().get(i))))
}

/// Whether `said` (in lower case) names macOS's TCC: `tcc` or its daemon
/// `tccd` as a word of its own, its database, its bundle or one of its
/// services (`kTCCServiceCalendar`). Never part of an account's name, an
/// email address or a host (`acme-tcc`, `me@tcc.example`,
/// `imap.tcc.example`), each read here as one word.
fn names_tcc(said: &str) -> bool {
    said.split(|c: char| !(c.is_alphanumeric() || "_-.+@".contains(c)))
        .map(|word| word.trim_matches('.'))
        .any(|word| matches!(word, "tcc" | "tccd" | "tcc.db") || word.starts_with("com.apple.tcc") || word.starts_with("ktccservice"))
}

/// Whether `said` holds `401` as an HTTP status: standing alone (never
/// inside a request id, a port, a longer number or a `file:401:5` line),
/// beside HTTP's words (`http`, `status`, `code`, `unauthorized`): never
/// "timed out after 401 ms".
fn says_401(said: &str) -> bool {
    if !["http", "status", "code", "unauthorized"].iter().any(|word| said.contains(word)) {
        return false;
    }
    let bytes = said.as_bytes();
    said.match_indices("401").any(|(at, _)| {
        let (before, after) = (at.checked_sub(1).and_then(|i| bytes.get(i)), bytes.get(at + 3));
        !in_word(before) && !in_word(after) && !(before == Some(&b':') && after == Some(&b':'))
    })
}

/// Whether `said` (in lower case) gives `status` as an HTTP answer outright,
/// right beside `http`, `status`, `code` or `error`: `http 401`,
/// `http/1.1 401`, `status_code=401`, `"code": 401`, `error 401`,
/// `(401 status)`, `401 error`, `(401) error`, `401: error`, `401 client
/// error`. Narrower than [`says_401`], which finds HTTP's words anywhere in
/// the line: never "https://… timed out after 401 ms". The client reads the
/// same (`AUTH_REFUSED`, setupEnd.ts).
fn answered(said: &str, status: &str) -> bool {
    said.match_indices(status).any(|(at, _)| answered_at(said, at, status))
}

/// [`answered`], of the `status` at `at` alone.
fn answered_at(said: &str, at: usize, status: &str) -> bool {
    const MARKS: &[&str] = &["http", "status", "statuscode", "code", "error"];
    let bytes = said.as_bytes();
    let end = at + status.len();
    if in_word(at.checked_sub(1).and_then(|i| bytes.get(i))) {
        return false;
    }
    let before = said[..at].trim_end_matches([' ', '"', '\'', ':', '=', '(']);
    // `http/1.1`'s version is no part of the word.
    let unversioned = before.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').strip_suffix('/').unwrap_or(before);
    let marked = |text: &str| MARKS.iter().any(|mark| text.strip_suffix(mark).is_some_and(|head| !head.ends_with(|c: char| c.is_ascii_alphanumeric())));
    (!in_word(bytes.get(end)) && (marked(before) || marked(unversioned))) || (!is_numbered(&said[..at]) && a_mark_follows(&said[end..]))
}

/// Whether what follows a status is one of HTTP's words, one to three of
/// `: ) -` or spaces between: ` error`, `) error`, `: error`, `-error`,
/// `" error`. Never an address (`401: http://…`).
fn a_mark_follows(after: &str) -> bool {
    const MARKS: &[&str] = &["http", "status", "error", "client error"];
    let after = after.strip_prefix(['"', '\'']).unwrap_or(after);
    let word = after.trim_start_matches(|c: char| c.is_ascii_whitespace() || ":)-".contains(c));
    (1..=3).contains(&(after.len() - word.len())) && MARKS.iter().any(|mark| word.strip_prefix(mark).is_some_and(|rest| !in_word(rest.as_bytes().first()) && !rest.starts_with("://")))
}

/// Whether the number after `before` counts or places something, so an
/// "error" after it is no status: a port or a line right after a colon
/// (`host:401 error connecting`), `#401`, `batch 401`, `line 401: error`.
/// Never a word with a colon (`batch: 401 error`), which says what failed.
fn is_numbered(before: &str) -> bool {
    const NUMBERED: &[&str] = &["batch", "block", "chunk", "column", "entry", "index", "item", "line", "offset", "page", "part", "port", "record", "row", "shard", "step"];
    let word = before.trim_end_matches([' ', '#', '"', '\'', '(']).rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next();
    before.ends_with([':', '#']) || word.is_some_and(|word| NUMBERED.contains(&word))
}

/// Whether `said` (in lower case) gives `429` as an HTTP answer: as
/// [`answered`] reads one, in brackets, after a word that gives an answer
/// (`answered 429`, `failed: 429`, `apierror: 429`), opening a sentence of
/// its own (`429: slow down`), or standing alone beside a rate limit's words
/// (`429 Too Many Requests`). Never a number of something else (`project 429
/// not found`, `failed: 429 items not found`).
fn says_429(said: &str) -> bool {
    const GIVES: &[&str] = &[
        "answered", "answered with", "returned", "responded", "responded with", "got", "received", "failed", "failed with", "upstream", "status is", "status was", "code is", "code was", "error", "exception",
    ];
    const COUNTED: &[&str] = &[
        "of", "items", "rows", "records", "results", "entries", "files", "lines", "bytes", "kb", "mb", "tests", "checks", "tools", "pages", "objects", "documents", "events", "messages", "users", "projects", "issues", "tasks",
        "jobs", "times", "ms", "s", "seconds",
    ];
    let bytes = said.as_bytes();
    let limited = says_wait(said) || RATE_LIMITED.iter().any(|word| said.contains(word));
    said.match_indices("429").any(|(at, _)| {
        let (before, after) = (&said[..at], &said[at + 3..]);
        let counted = after.strip_prefix(' ').and_then(|rest| rest.split(|c: char| !c.is_alphanumeric()).next()).is_some_and(|word| COUNTED.contains(&word));
        if counted {
            return false;
        }
        if answered_at(said, at, "429") {
            return true;
        }
        if in_word(at.checked_sub(1).and_then(|i| bytes.get(i))) || in_word(bytes.get(at + 3)) {
            return false;
        }
        let opens = (before.is_empty() || before.ends_with(": ")) && after.starts_with(':');
        let gives = before.trim_end_matches([' ', ':']);
        // "got a 429".
        let gives = gives.strip_suffix(" a").unwrap_or(gives);
        limited || opens || (before.ends_with('(') && after.starts_with(')')) || GIVES.iter().any(|word| gives.ends_with(word))
    })
}

/// Whether `said` tells of a sign-in that expired: `expired` beside a
/// sign-in's words, never a certificate's.
fn sign_in_expired(said: &str) -> bool {
    said.contains("expired") && !said.contains("certificate") && SIGN_IN_WORDS.iter().any(|word| said.contains(word))
}

/// The words of a sign-in's own flag in a test's JSON (`data.authenticated`,
/// `0.authenticated`, `logged_in`): its last part, in lower case.
const SIGNED_IN_KEYS: &[&str] = &["authenticated", "is_authenticated", "logged_in", "loggedin", "signed_in", "signedin"];

/// The words of a flag that says whether the service took the sign-in
/// (Cloudflare's `tokenValid`), in lower case: `false` once it turned the
/// token down, but null where it could not be asked. So only an explicit
/// `false` is a sign-out. A test held to one asks the service as it runs, so
/// its [`SIGNED_IN_KEYS`] flag is no local store's word either
/// ([`asks_the_service`]).
const TOKEN_VALID_KEYS: &[&str] = &["tokenvalid"];

/// The last part of a JSON check's path (`data.authenticated`), in lower case.
fn last_part(path: &str) -> String {
    path.rsplit('.').next().unwrap_or(path).to_lowercase()
}

/// Whether a way's test asks its service whether the sign-in holds: its
/// `test_json_match` names a flag of [`TOKEN_VALID_KEYS`], or it signs in
/// with a browser's session, which only the site itself can say still
/// holds. Such a test may say it is not signed in only because it reached
/// nothing: Cloudflare's `cf auth whoami` says `authenticated: false` where
/// an account sign-in's token ran out and could not be renewed, its sign-in
/// still on disk; `uber auth status` says `signedIn: false` where none of
/// Uber's surfaces answered, its session still saved.
fn asks_the_service(flow: AuthFlow, expect: &BTreeMap<String, Value>) -> bool {
    flow == AuthFlow::BrowserSession || expect.keys().any(|path| TOKEN_VALID_KEYS.contains(&last_part(path).as_str()))
}

/// Whether a check failed on its manifest's `test_json_match` holding a
/// sign-in's flag to `true` (`expect_json_matches`: "its test's JSON does
/// not say `data.authenticated` is true"): the test ran and answered that it
/// is not signed in. A flag of [`TOKEN_VALID_KEYS`] is one only where the
/// test said `false` (`... is true: it says false`), never null (an outage)
/// nor on a machine from before it said which. `local`: the sign-in's own
/// flag is read from a local store; where it is not ([`asks_the_service`]),
/// `false` may be an outage's and is none. `said` is in lower case. Any
/// other key, or any other value, is not read as a sign-out here.
fn json_says_signed_out(said: &str, local: bool) -> bool {
    const SAYS: &str = "its test's json does not say `";
    let Some(at) = said.find(SAYS) else {
        return false;
    };
    let rest = &said[at + SAYS.len()..];
    let Some((path, after)) = rest.split_once('`') else {
        return false;
    };
    let last = last_part(path);
    let after = after.trim_start();
    (local && SIGNED_IN_KEYS.contains(&last.as_str()) && after.starts_with("is true")) || (TOKEN_VALID_KEYS.contains(&last.as_str()) && after.starts_with("is true: it says false"))
}

/// What a check's failure says, by its words: a keychain that refused or
/// holds no item (signed out); a machine's permission; a sign-in that
/// ended; or a passing outage (a server that took the sign-in but did not
/// connect included, in any check). Anything else is, in a `background` check,
/// counted as passing (unreachable on the second in a row, never signed
/// out on words it does not know); in the member's own test, a sign-in
/// not to use until one passes (`expired`, as a failed check always was).
/// A way in that signs in with nothing (`none`: Burp Suite's) has no
/// sign-in to end: never `expired`, whatever it says; a machine's
/// permission denied, or else not reached (passing in the background, and
/// on a passing outage's words). A machine's permission macOS has not asked
/// for yet is no permission denied: not checked (`unchecked`), which
/// [`settled`] reads again by how the profile stood.
pub fn classify_reason(entry: &Entry, provider: Option<&str>, reason: &str, background: bool) -> (ProfileAuthState, bool) {
    let said = reason.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    let permission_denied = has(PERMISSION_DENIED) || names_tcc(&said);
    let way = entry.manifest.way(provider).ok();
    let flow = way.as_ref().map(|way| way.flow);
    if flow == Some(AuthFlow::None) {
        if permission_denied {
            return (ProfileAuthState::PermissionRevoked, false);
        }
        return (ProfileAuthState::Unreachable, background || has(TRANSIENT));
    }
    // The test answered, plainly, that it is not signed in (`wacli --json auth
    // status` exits 0 with `"authenticated": false`): signed out, never a
    // passing outage, in the background as in the member's own test. Not in
    // the background where the test asks its service as it runs: it says the
    // same with no network (the member's own test still ends below).
    if json_says_signed_out(&said, !way.is_some_and(|way| asks_the_service(way.flow, way.test_json_match))) {
        return (ProfileAuthState::Expired, false);
    }
    if (said.contains("keychain") && has(KEYCHAIN_REFUSED)) || said.contains("errsecauthfailed") || said.contains("errsecitemnotfound") {
        return (ProfileAuthState::Expired, false);
    }
    let local_permission = flow == Some(AuthFlow::LocalPermission);
    // macOS has not asked yet: nothing was refused or taken back, and it is
    // listed in no pane to be allowed in. Not checked, for a profile that
    // was not ([`settled`]), until the owner's press has macOS ask.
    if local_permission && said.contains(pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED) {
        return (ProfileAuthState::Unchecked, false);
    }
    if permission_denied || (local_permission && (said.contains("permission") || said.contains("denied") || said.contains("not allowed"))) {
        return (ProfileAuthState::PermissionRevoked, false);
    }
    // The sign-in was taken: before the sign-in words its answer carries
    // ("IMAP AUTHENTICATE XOAUTH2 failed: NO User is authenticated but not
    // connected").
    if SIGNED_IN_NOT_CONNECTED.iter().any(|phrase| starts_a_word(&said, phrase)) {
        return (ProfileAuthState::Unreachable, true);
    }
    if has(AUTH_ENDED) || sign_in_expired(&said) {
        return (ProfileAuthState::Expired, false);
    }
    // The server answered, and refused who asked, whatever words of a
    // connection stand beside it ("Failed to connect to MCP server: HTTP
    // 401"). A 403 only in the member's own test: a service answers one for
    // a rate limit or a firewall too, and no background check signs a
    // profile out on that. One that says so itself is a passing outage in
    // any check, as a 429 is.
    let forbidden = answered(&said, "403");
    let rate_limited = says_429(&said) || (forbidden && (has(RATE_LIMITED) || says_wait(&said)));
    if answered(&said, "401") || (!background && forbidden && !rate_limited) {
        return (ProfileAuthState::Expired, false);
    }
    // A passing outage's words before a bare `401`: "timed out after 401
    // ms" beside a URL is no sign-out, nor is "AUTHENTICATE failed:
    // connection reset" (without the server's own `NO`).
    if rate_limited || has(TRANSIENT) {
        return (ProfileAuthState::Unreachable, true);
    }
    if says_401(&said) || said.contains("authenticate failed") {
        return (ProfileAuthState::Expired, false);
    }
    if background {
        return (ProfileAuthState::Unreachable, true);
    }
    (ProfileAuthState::Expired, false)
}

/// What a machine's answer to a check says ([`classify_reason`]): not
/// found is `missing_binary`, never a profile left as it was.
pub fn classify(entry: &Entry, provider: Option<&str>, probed: &IntegrationResult, background: bool) -> Found {
    match probed {
        IntegrationResult::Probed { found: false, reason, .. } => {
            Found::Broken { state: ProfileAuthState::MissingBinary, transient: false, reason: reason.clone().unwrap_or_else(|| format!("{} is not installed on that machine", entry.name())) }
        }
        IntegrationResult::Probed { ok: true, .. } => Found::Ok,
        IntegrationResult::Probed { reason, .. } => {
            let reason = reason.clone().unwrap_or_else(|| "its check did not pass".into());
            let (state, transient) = classify_reason(entry, provider, &reason, background);
            Found::Broken { state, transient, reason }
        }
        IntegrationResult::Refused { reason } => Found::Unknown(reason.clone()),
        _ => Found::Unknown("the machine answered something else".into()),
    }
}

// ------------------------------------------------------------ remote MCP

/// A hosted (`remote_mcp`) server's check, run on the hub: its sign-in
/// renewed silently where due (never a browser), then `initialize` and
/// `tools/list` over public HTTPS, no redirect. A server that signs in
/// with nothing has no sign-in to break: the member's own test calls it
/// with no token; a `background` check says nothing of it
/// ([`Found::Unknown`]).
pub async fn remote_check(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, background: bool) -> Found {
    remote_check_within(way, entry, row, background, REMOTE_WITHIN).await
}

/// [`remote_check`], its server given `within` to renew and list its tools.
async fn remote_check_within(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, background: bool, within: Duration) -> Found {
    let provider = row.provider.as_deref();
    let auth = match super::remote_mcp_auth(entry, provider) {
        Ok(auth) => auth,
        Err(why) => return Found::Unknown(why),
    };
    // A keyless server's profile not checked yet (made by a sheet whose test did not reach it) is checked
    // in the background too, so it heals to `ok` once the server answers (Wave 2C).
    if !auth.signs_in && background && row.auth_state != ProfileAuthState::Unchecked {
        return Found::Unknown("it signs in with nothing: no sign-in to check".into());
    }
    if let Some(held) = remote_metered_hold(entry, &auth, background) {
        return held;
    }
    let endpoints = match entry.remote_mcp_endpoints(provider, &entry.kept_fields(Some(row))) {
        Ok(endpoints) => endpoints,
        // A value kept that its manifest no longer takes (a site since gone):
        // it reaches no server until signed in again, never left as it stood.
        // One that signs in with nothing has no sign-in to end
        // ([`classify_reason`]): not reached, as a passing outage is, so a
        // profile not checked yet stays so (never `unreachable`, which is
        // usable) and heals once its value is mended.
        Err(reason) => {
            let state = if auth.signs_in { ProfileAuthState::Expired } else { ProfileAuthState::Unreachable };
            return Found::Broken { state, transient: !auth.signs_in, reason };
        }
    };
    let Some(endpoint) = endpoints.into_iter().next() else { return Found::Unknown("it names no server".into()) };
    let Some(mcp) = way.mcp.get() else { return Found::Unknown("the hub is still starting".into()) };
    let keyed = auth.api_key.is_some();
    // The check is a Read-only call whatever the profile's level: held to
    // the Read-only ceiling, as the member's own test is.
    let (read_only_tools, tier_tools) = crate::mcp_proxy::tier_lists(entry, pill_proto::CapabilityTier::ReadOnly);
    let plan = crate::mcp_proxy::RemotePlan {
        integration: entry.id.clone(),
        server_name: endpoint.name,
        url: endpoint.url,
        headers: endpoint.headers,
        token_key: crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str())),
        tier: row.capability_tier,
        auth,
        tool_most: usize::MAX,
        read_only_tools,
        tier_tools,
    };
    // The member looks whether it is back: its token endpoint is asked, though
    // it is left alone for a while by everyone else.
    if !background {
        mcp.ask_sign_in_anew(&plan.token_key);
    }
    // A key its service's own check proves is held to it here too, so one
    // revoked since is found out. One that cannot be made says nothing.
    let site = match plan.auth.api_key.as_deref().map(|key| crate::remote_mcp_key::site_of(entry, row, key)) {
        Some(Ok(site)) => site,
        Some(Err(why)) => return Found::Unknown(why),
        None => None,
    };
    // One that was billed where only a refusal proves the key is not made
    // again by itself: the member's own test makes it, and ends this as it
    // passes.
    if background && site.as_ref().is_some_and(|site| site.billed_2xx) && crate::remote_mcp_key::billed_last(row) {
        return Found::Unknown("its last key check may have been billed: a background check spends nothing; the member's own test checks it".into());
    }
    match mcp.probe_remote(&plan, site.as_ref(), within).await {
        crate::mcp_proxy::RemoteHealth::Ok(_) => Found::Ok,
        crate::mcp_proxy::RemoteHealth::SignedOut(reason) => {
            let reason = if keyed { key_signed_out_words(entry.name(), row.auth_state, row.auth_reason.as_deref(), &reason) } else { reason };
            Found::Broken { state: ProfileAuthState::Expired, transient: false, reason }
        }
        crate::mcp_proxy::RemoteHealth::Away(reason) if reason == crate::remote_mcp_key::BILLED => crate::remote_mcp_key::billed_found(entry, row),
        crate::mcp_proxy::RemoteHealth::Away(reason) => Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason },
        // Waited on now, and not answered: a failure, whoever started it. But
        // one started by the last test is the same request still, never a
        // second failure to a background check: that test counted it as it
        // stopped waiting on it, or passed without it on a token still good.
        // The member's own test was asked for and had no answer, so it always
        // says so.
        crate::mcp_proxy::RemoteHealth::Unanswered { why, until, at_ms } => {
            if background && last_tested_now(&way.record, row).await.is_some_and(|tested| at_ms <= tested) {
                Found::Waiting { reason: why, retry_at: until }
            } else {
                Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: why }
            }
        }
        // Nothing was asked of it now. A request someone else (a turn, a
        // trigger) made since the last test is a failure no test knows of
        // yet, so an outage they keep running into is still found; one made by
        // then is no second one, though it failed only later: that test
        // counted it as it stopped waiting on it, or passed without it on a
        // token still good.
        crate::mcp_proxy::RemoteHealth::Waiting { why, until, at_ms } => {
            if background && last_tested_now(&way.record, row).await.is_some_and(|tested| at_ms > tested) {
                Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: why }
            } else {
                Found::Waiting { reason: why, retry_at: until }
            }
        }
    }
}

/// When a profile was last tested, as its check ends: never by the `row` the
/// check was scheduled with, which a member's own test may have passed by
/// since (what it found is kept already). `row`'s where it is not read.
async fn last_tested_now(record: &Record, row: &IntegrationProfileRow) -> Option<Millis> {
    let id = row.id.clone();
    match record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await {
        Ok(Some(now)) => now.last_tested_at,
        _ => row.last_tested_at,
    }
}

// What a renewal says of a sign-in with none kept (`McpHub::probe_remote`):
// one constant, so this reading never drifts from its words.
use crate::mcp_proxy::NOT_SIGNED_IN;

/// Why a hosted server's API key is signed out, in the words of the
/// member's own test ([`crate::remote_mcp_key`]), so a background check
/// never puts its own words over the test's: no key kept, on a profile
/// already signed out with why, keeps why (the test refused the key and let
/// it go); no key kept otherwise says to paste it again; a key kept for
/// another server address says so; any other (the server refused it) says
/// it was refused.
fn key_signed_out_words(name: &str, state: ProfileAuthState, kept: Option<&str>, reason: &str) -> String {
    if reason == NOT_SIGNED_IN {
        if let Some(kept) = kept.map(str::trim).filter(|kept| state == ProfileAuthState::Expired && !kept.is_empty()) {
            return kept.to_owned();
        }
        return crate::remote_mcp_key::not_kept_words(name);
    }
    if reason.contains("another server") {
        return crate::remote_mcp_key::KEPT_ELSEWHERE.to_owned();
    }
    crate::remote_mcp_key::refused_words(name)
}

/// A background check of a hosted server whose test is metered (its
/// manifest's `auth.test_metered`) that would spend: an API key is proved
/// only by its check call ([`crate::mcp_proxy::McpHub::probe_remote`]),
/// billed, and a listing proves nothing of it, so nothing is said
/// ([`Found::Unknown`]) and nothing is called. An OAuth sign-in's check
/// calls no tool (it renews and lists), so it runs as planned; the
/// member's own `Test connection` (`background` false) always does.
fn remote_metered_hold(entry: &Entry, auth: &super::RemoteMcpAuth, background: bool) -> Option<Found> {
    (background && entry.manifest.auth.test_metered && auth.api_key.is_some())
        .then(|| Found::Unknown("its test is metered (each call is billed) and an API key is proved only by calling it: a background check spends nothing; the member's own test checks it".into()))
}

/// A metered test's background check that passed ([`background_op`]: its
/// program, secrets and free handshake alone) proves nothing of its key:
/// a profile found signed out (`expired`) is left so ([`Found::Unknown`])
/// until the member's own test passes or its secret is set again. Any
/// other finding is as found.
fn hold_metered_ok(entry: &Entry, state: ProfileAuthState, found: Found) -> Found {
    if found == Found::Ok && state == ProfileAuthState::Expired && entry.manifest.auth.test_metered {
        return Found::Unknown("its test is metered: a background check proves only its program and secrets, so a profile signed out stays so until its own test passes or its key is set again".into());
    }
    found
}

/// A permission macOS has not asked for ([`classify_reason`]'s
/// `unchecked`), by how the profile stood: one not checked yet stays so,
/// with nothing told; one that stood any other way is said to be missing
/// its permission (`permission_revoked`), for the same reason. For one that
/// worked, that is what it had, lost (a privacy reset, a new Mac, Pill Node
/// under another identity): an incident, told as any other. For one that
/// never did (its program was missing until now), nothing was lost: it
/// reads the same, since its way on is the same, and the record opens no
/// incident for a profile no check has found good. Its last good check is
/// not looked at here: it outlives a move to another machine. Any other
/// finding is as found.
fn unasked_of(state: ProfileAuthState, found: Found) -> Found {
    match found {
        Found::Broken { state: ProfileAuthState::Unchecked, transient, reason } if state != ProfileAuthState::Unchecked => Found::Broken { state: ProfileAuthState::PermissionRevoked, transient, reason },
        found => found,
    }
}

/// What is said of a profile removed while it was checked: nothing.
const REMOVED_MEANWHILE: &str = "its profile was removed while it was checked";

/// A profile's state as its check ends, never the one `row` was read with
/// before it: none once it is removed, `row`'s where the record is not read.
async fn state_now(record: &crate::record::Record, row: &IntegrationProfileRow) -> Option<ProfileAuthState> {
    let id = row.id.clone();
    match record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await {
        Ok(now) => now.map(|now| now.auth_state),
        Err(_) => Some(row.auth_state),
    }
}

/// [`unasked_of`], by the profile's state as the check ends ([`state_now`]):
/// macOS's question may have waited a minute between. Nothing is said of
/// one removed meanwhile. One moved after this is the record's to see
/// ([`IntegrationProfileChecked::checked_at`]).
pub(super) async fn settled(record: &crate::record::Record, row: &IntegrationProfileRow, found: Found) -> Found {
    if !matches!(found, Found::Broken { state: ProfileAuthState::Unchecked, .. }) {
        return found;
    }
    match state_now(record, row).await {
        Some(state) => unasked_of(state, found),
        None => Found::Unknown(REMOVED_MEANWHILE.into()),
    }
}

/// One check of a profile, as the background runs it: a hosted server's
/// on the hub ([`remote_check`]), any other on `node`, held to what reads
/// and spends nothing ([`background_op`]), a permission not asked for read
/// by how the profile stood ([`settled`]), and a metered one's pass never
/// taken for a key proved ([`hold_metered_ok`]).
async fn check_once(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, node: Option<&pill_proto::NodeId>) -> Found {
    let found = settled(&way.record, row, checked_once(way, entry, row, node).await).await;
    if found != Found::Ok || !entry.manifest.auth.test_metered {
        return found;
    }
    // Its state read again as the check ends, never the one it was
    // scheduled with: a member's own test that failed while this one waited
    // its turn or ran (it signed the profile out) is never written over.
    match state_now(&way.record, row).await {
        Some(state) => hold_metered_ok(entry, state, found),
        None => Found::Unknown(REMOVED_MEANWHILE.into()),
    }
}

/// [`check_once`], as found.
async fn checked_once(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, node: Option<&pill_proto::NodeId>) -> Found {
    if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        return remote_check(way, entry, row, true).await;
    }
    let Some(node) = node else { return Found::Unknown("no machine keeps it".into()) };
    let Some(files) = way.files() else { return Found::Unknown("the hub is still starting".into()) };
    // A sign-in the hub keeps for the program (`oauth_pkce`) is renewed and
    // handed to the machine first, as a member's test does: never checked
    // with a token that only ran out since the last renewal.
    if let Err(reason) = super::oauth_pkce::ensure_fresh(way, entry, row, node).await {
        return classify(entry, row.provider.as_deref(), &IntegrationResult::Refused { reason }, true);
    }
    let op = match plan_probe(entry, Some(row), pill_proto::integrations_exec::EXEC_TIMEOUT_DEFAULT_MS) {
        Ok(op) => background_op(entry, op),
        Err(why) => return Found::Unknown(why),
    };
    let wait = match &op {
        IntegrationOp::Probe { timeout_ms, .. } => Duration::from_millis(timeout_ms.saturating_mul(2)),
        _ => Duration::from_millis(pill_proto::integrations_exec::EXEC_TIMEOUT_DEFAULT_MS),
    };
    match files.integration_for_profile(node, Some(&row.id), op, wait + ANSWER_GRACE).await {
        Ok(probed) => {
            super::oauth_pkce::missed(way, node, &probed);
            classify(entry, row.provider.as_deref(), &super::app_named(entry, super::pair_checked(Some(row), probed, true)), true)
        }
        Err(why) => Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: format!("its machine did not answer the check: {why}") },
    }
}

// --------------------------------------------------------------- alerting

/// Whether a profile's sign-in may be made again by the owner's assistant,
/// by its kind: only a sign-in found ended, of a way in a person can do
/// again by hand (a browser session, a device code). Never a machine's
/// permission, a missing program, an outage, a locked vault, a QR link, an
/// extension's pairing, an API key or an OAuth consent.
pub fn auto_reauth_eligible(flow: Option<AuthFlow>, state: ProfileAuthState) -> bool {
    state == ProfileAuthState::Expired && matches!(flow, Some(AuthFlow::BrowserSession | AuthFlow::DeviceCode))
}

/// The standing approvals' gates a profile's sign-in again is covered by,
/// most specific first.
pub fn profile_gates(integration_id: &str, slug: &str) -> [String; 2] {
    [format!("integration.auto_reauth:{integration_id}:{slug}"), format!("integration.auto_reauth:{integration_id}")]
}

/// The standing approval's gate a legacy connection's sign-in again is
/// covered by.
pub fn connection_gate(connection: &ConnectionId) -> String {
    format!("connection.auto_reauth:{connection}")
}

/// The member's standing approval for the owner's assistant to sign in
/// again (`RuleKind::Standing`, as `derive::standing_for` reads it for the
/// owner's assistant thread): the first gate one covers. None without an
/// assistant thread, or a rule.
pub fn standing(store: &SqliteStore, gates: &[String], now: Millis) -> Result<Option<RuleId>, StoreError> {
    let Some(thread) = store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|workspace| workspace.assistant_thread) else { return Ok(None) };
    for gate in gates {
        if let Some(covered) = store.standing_for(&thread, gate, None, now)?.into_iter().next() {
            return Ok(Some(covered.rule.id));
        }
    }
    Ok(None)
}

/// The words of Personal & Home, where a profile or connection reaches
/// work outside projects.
pub const HOME_SCOPE: &str = "Personal & Home";

/// The open, unsealed projects, by id, with their names: what an alert may
/// name. A sealed compartment's project is never among them.
fn open_projects(store: &SqliteStore) -> Result<Vec<Project>, StoreError> {
    let sealed: HashSet<_> = store.all::<Compartment>()?.into_iter().filter(|c| c.sealed).map(|c| c.id).collect();
    Ok(store.all::<Project>()?.into_iter().filter(|p| p.state != ProjectState::Archived && !p.compartment.as_ref().is_some_and(|c| sealed.contains(c))).collect())
}

/// What a profile's sign-in reaches, said for the owner's assistant: Personal
/// & Home where a place outside projects is given it, and each open
/// project it is given to, by name. Never a sealed compartment's project:
/// its name, slug or id.
pub fn profile_scope(store: &SqliteStore, row: &IntegrationProfileRow) -> Result<Vec<String>, StoreError> {
    let open = open_projects(store)?;
    let mut scope: Vec<String> = Vec::new();
    if let Some(reach) = row.git_config.as_ref().and_then(|git| git.legacy_reach.as_ref()) {
        return reach_scope(store, reach);
    }
    for policy in store.integration_policies_of(&row.integration_id)? {
        if !(policy.all_profiles || policy.profiles.iter().any(|grant| grant.profile == row.id)) {
            continue;
        }
        match &policy.place {
            IntegrationPlace::Home => scope.push(HOME_SCOPE.to_owned()),
            IntegrationPlace::Project { project } => {
                if let Some(found) = open.iter().find(|p| &p.id == project) {
                    scope.push(found.name.trim().to_owned());
                }
            }
        }
    }
    Ok(tidy(scope))
}

/// [`profile_scope`] of a reach (a legacy connection's, a moved Git
/// account's): Personal & Home where it reaches threads outside projects,
/// and each open, unsealed project it names.
pub fn reach_scope(store: &SqliteStore, reach: &Reach) -> Result<Vec<String>, StoreError> {
    let mut scope: Vec<String> = Vec::new();
    if reach.threads != ThreadReach::None {
        scope.push(HOME_SCOPE.to_owned());
    }
    for project in open_projects(store)? {
        if reach.names(&project.id, project.compartment.as_ref()) {
            scope.push(project.name.trim().to_owned());
        }
    }
    Ok(tidy(scope))
}

fn tidy(mut scope: Vec<String>) -> Vec<String> {
    scope.retain(|name| !name.is_empty());
    let home = scope.iter().any(|name| name == HOME_SCOPE);
    scope.retain(|name| name != HOME_SCOPE);
    scope.sort();
    scope.dedup();
    if home {
        scope.insert(0, HOME_SCOPE.to_owned());
    }
    scope
}

/// Whether the member was asked already, or answered: an open ask with a
/// sign-in part for it unanswered, or one dismissed (no, or words) since
/// `since` (the incident began). `profile` or `connection` names it.
pub fn held_back(asks: &[Ask], profile: Option<&IntegrationProfileId>, connection: Option<&ConnectionId>, since: Option<Millis>) -> Option<&'static str> {
    for ask in asks {
        for part in &ask.parts {
            let PartSpec::Connect { connection: named_connection, integration_profile, .. } = &part.spec else { continue };
            let names = (profile.is_some() && integration_profile.as_ref() == profile) || (connection.is_some() && named_connection.as_ref() == connection);
            if !names {
                continue;
            }
            match &part.answer {
                None if ask.state == AskState::Open => return Some("an ask for it is open"),
                Some(answer) if matches!(answer.value, AnswerValue::No | AnswerValue::Text { .. }) && since.is_none_or(|since| answer.at >= since) => {
                    return Some("the member dismissed its ask in this incident");
                }
                _ => {}
            }
        }
    }
    None
}

/// What Pill tells the owner's assistant of one broken sign-in.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Alert {
    pub integration_id: Option<String>,
    pub integration_name: String,
    pub profile_id: Option<IntegrationProfileId>,
    pub profile_slug: Option<String>,
    pub connection_id: Option<ConnectionId>,
    pub account_label: String,
    pub state: String,
    pub reason: String,
    pub incident_epoch: u64,
    pub auto_reauth_eligible: bool,
    pub auto_reauth_permitted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing_rule_id: Option<RuleId>,
    pub affected_scope: Vec<String>,
}

/// A state in a few plain words.
fn state_words(state: &str) -> &'static str {
    match state {
        "expired" => "signed out",
        "permission_revoked" => "missing a permission on its machine",
        "missing_binary" => "not installed on its machine",
        "unreachable" => "not answering",
        "sign_in" => "signed out",
        _ => "not working",
    }
}

impl Alert {
    /// The message: a line a person reads, the facts as JSON, and how the
    /// assistant goes on ([`crate::runner::prompt::INTEGRATION_HEALTH_GUIDE`]).
    pub fn text(&self) -> String {
        let named = match (&self.profile_slug, self.account_label.trim()) {
            (_, account) if !account.is_empty() => format!("{} · {account}", self.integration_name),
            (Some(slug), _) => format!("{} · {slug}", self.integration_name),
            (None, _) => self.integration_name.clone(),
        };
        let scope = if self.affected_scope.is_empty() { "nothing given to it yet".to_owned() } else { self.affected_scope.join(" · ") };
        let facts = serde_json::to_string(&json!({ "integration_health": self })).unwrap_or_default();
        format!(
            "Pill's health check: {named} is {}.\nWhy: {}\nAffects: {scope}\n```json\n{facts}\n```\n{}",
            state_words(&self.state),
            self.reason.trim(),
            crate::runner::prompt::INTEGRATION_HEALTH_GUIDE
        )
    }

    /// `assistant.a2a.send`, from Pill to the owner's assistant.
    pub fn command(&self) -> Command {
        Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Owner), on_behalf: None, kind: A2aKind::Alert, text: self.text(), urgent: false, spend: None })
    }
}

/// The alert a profile's incident is told with, as the record holds it
/// now: none when no incident waits to be told (it is good, or told), and
/// `Err` with why when one waits but is held back: kept for sealed work
/// the owner's assistant never reaches (`assistant_sees_integration_profile`),
/// or the member asked already ([`held_back`]). One held back is marked
/// told, never told later.
pub fn profile_alert(store: &SqliteStore, row: &IntegrationProfileRow, integration_name: &str, flow: Option<AuthFlow>, now: Millis) -> Result<Option<Result<Alert, &'static str>>, StoreError> {
    if !row.auth_state.unhealthy() || row.health_incident_epoch <= row.health_notified_epoch {
        return Ok(None);
    }
    if !store.assistant_sees_integration_profile(&row.id)? {
        return Ok(Some(Err("it is kept for sealed work the owner's assistant does not reach")));
    }
    let asks = store.connect_asks(Some(&row.id), None)?;
    if let Some(why) = held_back(&asks, Some(&row.id), None, row.health_incident_at) {
        return Ok(Some(Err(why)));
    }
    let eligible = auto_reauth_eligible(flow, row.auth_state);
    let rule = if eligible { standing(store, &profile_gates(&row.integration_id, &row.slug), now)? } else { None };
    Ok(Some(Ok(Alert {
        integration_id: Some(row.integration_id.clone()),
        integration_name: integration_name.to_owned(),
        profile_id: Some(row.id.clone()),
        profile_slug: Some(row.slug.clone()),
        connection_id: None,
        account_label: row.account_label.clone(),
        state: row.auth_state.as_str().to_owned(),
        reason: row.auth_reason.clone().or_else(|| row.last_health_error.clone()).unwrap_or_else(|| "its check did not pass".into()),
        incident_epoch: row.health_incident_epoch,
        auto_reauth_eligible: eligible,
        auto_reauth_permitted: rule.is_some(),
        standing_rule_id: rule,
        affected_scope: profile_scope(store, row)?,
    })))
}

/// Whether a refusal is of a command id this record holds already: the
/// same command sent before (a hub started again, a failover), so what it
/// did stands.
fn sent_before(rejected: &pill_proto::Rejected) -> bool {
    matches!(rejected, pill_proto::Rejected::IdReused { .. })
}

/// A standing approval's use logged before the alert says it may be used
/// (`rule.used`, as the owner's assistant thread's: its limits bind and its
/// notice after use is sent, never silently unlimited). None (the alert
/// then says not permitted) when its limits refuse it: no `reason` is
/// given, so a use inside its minimum gap is refused too.
async fn use_standing(record: &Record, alert: &mut Alert, key: &str) {
    let Some(rule) = alert.standing_rule_id.clone() else { return };
    let thread = record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.ok().flatten();
    let used = Command::RuleUsed(pill_proto::command::RuleUsed { rule, thread, item: None, thing: None, reason: None });
    match record.hub(format!("integration-health-rule-used:{key}"), used).await {
        Ok(_) => {}
        Err(why) if sent_before(&why) => {}
        Err(why) => {
            eprintln!("pill-hub: {key}: the standing approval to sign in again was not used ({why:?}): told as not permitted");
            alert.auto_reauth_permitted = false;
            alert.standing_rule_id = None;
        }
    }
}

/// Tells the owner's assistant of a profile's incident, once: the alert
/// ([`profile_alert`]) sent as Pill, its standing approval's use logged
/// first ([`use_standing`]), then the incident marked told
/// (`notified_epoch`). Each under a command id of the profile and the
/// incident, so a hub started again, or a failover, never tells it twice.
/// One held back is marked told too. Whether it was told or held back:
/// false when it is to be tried again later.
pub async fn tell_profile(record: &Record, profile: &IntegrationProfileId, integration_name: String, flow: Option<AuthFlow>) -> bool {
    let id = profile.clone();
    let now = record.now();
    let read = record
        .read(move |store| {
            let Some(row) = store.find::<IntegrationProfileRow>(id.as_str())? else { return Ok(None) };
            Ok(profile_alert(store, &row, &integration_name, flow, now)?.map(|alert| (alert, row.health_incident_epoch)))
        })
        .await;
    let (alert, epoch) = match read {
        Ok(Some(found)) => found,
        Ok(None) => return true,
        Err(why) => {
            eprintln!("pill-hub: profile {profile}'s health was not read to tell: {why}");
            return false;
        }
    };
    let key = format!("{profile}:{epoch}");
    match alert {
        Ok(mut alert) => {
            use_standing(record, &mut alert, &key).await;
            match record.hub(format!("integration-health-alert:{key}"), alert.command()).await {
                Ok(_) => {}
                Err(why) if sent_before(&why) => {}
                Err(why) => {
                    eprintln!("pill-hub: profile {profile}'s health was not told to the owner's assistant: {why:?}");
                    return false;
                }
            }
        }
        Err(why) => eprintln!("pill-hub: profile {profile}'s incident {epoch} is not told: {why}"),
    }
    let told = IntegrationProfileChecked { notified_epoch: Some(epoch), ..IntegrationProfileChecked::found(profile.clone(), ProfileAuthState::Ok, None) };
    match record.hub(format!("integration-health-told:{key}"), Command::HubIntegrationProfileChecked(told)).await {
        Ok(_) => true,
        Err(why) if sent_before(&why) => true,
        Err(why) => {
            eprintln!("pill-hub: profile {profile}'s incident {epoch} was not marked told: {why:?}");
            false
        }
    }
}

/// The alert a legacy connection found signed out is told with: none when
/// it is kept for sealed work the owner's assistant does not reach
/// (`assistant_sees_reach`), or an ask for it is open already.
pub fn connection_alert(store: &SqliteStore, row: &Connection, now: Millis) -> Result<Option<Alert>, StoreError> {
    if row.state != ConnectionState::SignIn {
        return Ok(None);
    }
    if !store.assistant_sees_reach(&row.reach)? {
        eprintln!("pill-hub: connection {} is signed out; kept for sealed work, it is not told to the owner's assistant", row.id);
        return Ok(None);
    }
    let asks = store.connect_asks(None, Some(&row.id))?;
    if held_back(&asks, None, Some(&row.id), Some(now)).is_some() {
        return Ok(None);
    }
    let eligible = matches!(row.backend, ConnectionBackend::Cli { .. });
    let rule = if eligible { standing(store, &[connection_gate(&row.id)], now)? } else { None };
    Ok(Some(Alert {
        integration_id: None,
        integration_name: row.name.trim().to_owned(),
        profile_id: None,
        profile_slug: None,
        connection_id: Some(row.id.clone()),
        account_label: String::new(),
        state: "sign_in".into(),
        reason: row.last_reason.clone().unwrap_or_else(|| "it needs a sign-in".into()),
        incident_epoch: row.last_checked.map_or(0, |at| at.max(0) as u64),
        auto_reauth_eligible: eligible,
        auto_reauth_permitted: rule.is_some(),
        standing_rule_id: rule,
        affected_scope: reach_scope(store, &row.reach)?,
    }))
}

/// Tells the owner's assistant of a legacy connection newly found signed
/// out (`crate::connections`), once: on the check that found it so, under
/// a command id of the connection and that check.
pub async fn tell_connection(record: &Record, connection: &ConnectionId) {
    let id = connection.clone();
    let now = record.now();
    let read = record
        .read(move |store| match store.find::<Connection>(id.as_str())? {
            Some(row) => connection_alert(store, &row, now),
            None => Ok(None),
        })
        .await;
    match read {
        Ok(Some(mut alert)) => {
            let key = format!("{connection}:{}", alert.incident_epoch);
            use_standing(record, &mut alert, &key).await;
            match record.hub(format!("connection-health-alert:{key}"), alert.command()).await {
                Ok(_) => {}
                Err(why) if sent_before(&why) => {}
                Err(why) => eprintln!("pill-hub: connection {connection}'s sign-in was not told to the owner's assistant: {why:?}"),
            }
        }
        Ok(None) => {}
        Err(why) => eprintln!("pill-hub: connection {connection} was not read to tell: {why}"),
    }
}

/// A command id of this process: its nonce and a count, never repeated by
/// a hub started again.
pub(crate) fn command_id(what: &str, key: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("{what}:{key}:{}:{}", crate::files::process_nonce(), NEXT.fetch_add(1, Ordering::Relaxed))
}

// ---------------------------------------------------------------- the loop

/// The checks sent, and the incidents being told.
#[derive(Default)]
struct Seen {
    /// Profiles being checked now.
    going: HashSet<IntegrationProfileId>,
    /// When each profile's last check was sent, as this hub saw it.
    tried: HashMap<IntegrationProfileId, Instant>,
    /// Profiles whose incident is being told now.
    telling: HashSet<IntegrationProfileId>,
    /// Profiles whose last telling failed, until when they wait
    /// ([`TELL_RETRY`]).
    tell_after: HashMap<IntegrationProfileId, Instant>,
    /// Profiles whose last check said nothing ([`Found::Unknown`]: a
    /// machine that refused it, a plan that could not be made, a hosted
    /// server with no sign-in), until when they wait: their interval, never
    /// every pass; or, asked nothing new for now ([`Found::Waiting`]), until
    /// just past that.
    quiet_until: HashMap<IntegrationProfileId, Instant>,
}

/// A check or a telling under way: ended however its task ends.
struct Going {
    seen: Arc<Mutex<Seen>>,
    id: IntegrationProfileId,
    telling: bool,
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.telling {
            seen.telling.remove(&self.id);
        } else {
            seen.going.remove(&self.id);
        }
    }
}

/// The hub's integration health checks.
pub struct IntegrationHealth {
    way: Arc<WayIn>,
    /// One interval for every profile, unjittered
    /// (`PILL_INTEGRATION_HEALTH_CHECK_MS`).
    every: Option<Duration>,
    tick: Duration,
    next: Mutex<tokio::time::Instant>,
    seen: Arc<Mutex<Seen>>,
    room: Arc<Semaphore>,
    woken: Arc<Notify>,
    pending: Arc<AtomicBool>,
    /// The checks and tellings under way, ended when this is dropped.
    under_way: Detached,
}

impl IntegrationHealth {
    pub fn new(way: Arc<WayIn>, every_ms: Option<u64>) -> IntegrationHealth {
        let every = every_ms.map(|ms| Duration::from_millis(ms.max(LEAST_EVERY_MS)));
        let tick = every.map_or(TICK, |every| every.min(TICK));
        IntegrationHealth {
            way,
            every,
            tick,
            next: Mutex::new(tokio::time::Instant::now()),
            seen: Arc::default(),
            room: Arc::new(Semaphore::new(AT_ONCE)),
            woken: Arc::default(),
            pending: Arc::new(AtomicBool::new(true)),
            under_way: Detached::default(),
        }
    }

    /// Resolves when a pass is due: its tick came (one deadline, however
    /// often this is asked again), or a check ended.
    pub async fn woken(&self) {
        let at = *self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        tokio::select! {
            _ = tokio::time::sleep_until(at) => {
                *self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = tokio::time::Instant::now() + self.tick;
            }
            _ = self.woken.notified() => {}
        }
        self.pending.store(true, Ordering::SeqCst);
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Start the checks due now, and tell each incident not told yet. Only
    /// when woken ([`IntegrationHealth::woken`]) or on the slow tick (`full`).
    pub async fn pass(&self, full: bool) {
        if !self.pending.swap(false, Ordering::SeqCst) && !full {
            return;
        }
        let read = self
            .way
            .record
            .read(|store| {
                let running = store.find::<Workspace>(WORKSPACE_KEY)?.is_none_or(|w| w.hub_state == HubState::Running);
                Ok((running, store.all::<IntegrationProfileRow>()?, store.all::<IntegrationConnectionRow>()?))
            })
            .await;
        let (running, profiles, connections) = match read {
            Ok(read) => read,
            Err(why) => {
                eprintln!("pill-hub: the record was not read for its integrations' health: {why}");
                return;
            }
        };
        // Paused or off, nothing starts.
        if !running {
            return;
        }
        let now = self.way.record.now();
        let catalog = self.way.custom_plugins.for_owner();
        {
            let mut seen = self.seen();
            seen.tried.retain(|id, _| profiles.iter().any(|row| &row.id == id));
            let now = Instant::now();
            seen.tell_after.retain(|_, until| *until > now);
            seen.quiet_until.retain(|_, until| *until > now);
        }
        for row in profiles {
            let Some(entry) = catalog.get(&row.integration_id).cloned() else { continue };
            let flow = entry.manifest.way(row.provider.as_deref()).map(|way| way.flow).ok();
            // An incident not told yet: told now, once.
            let pending = row.auth_state.unhealthy() && row.health_incident_epoch > row.health_notified_epoch;
            // One lock: waiting after a failed telling, or told now.
            let tell = pending && {
                let mut seen = self.seen();
                !seen.tell_after.contains_key(&row.id) && seen.telling.insert(row.id.clone())
            };
            if tell {
                let going = Going { seen: self.seen.clone(), id: row.id.clone(), telling: true };
                let record = self.way.record.clone();
                let seen = self.seen.clone();
                let (id, name) = (row.id.clone(), entry.name().to_owned());
                self.under_way.spawn(async move {
                    if !tell_profile(&record, &id, name, flow).await {
                        seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tell_after.insert(id, Instant::now() + TELL_RETRY);
                    }
                    drop(going);
                });
            }
            let connection = connections.iter().find(|c| c.integration_id == row.integration_id);
            let signing_in = row.auth_state == ProfileAuthState::Unchecked && self.way.owner_steps.live_for(row.id.as_str());
            if skipped(&row, connection, now, signing_in).is_some() || !due(&entry, &row, now, self.every) {
                continue;
            }
            {
                let seen = self.seen();
                if seen.going.contains(&row.id) || seen.quiet_until.contains_key(&row.id) || seen.tried.get(&row.id).is_some_and(|at| at.elapsed() < RETRY.min(self.every.unwrap_or(RETRY))) {
                    continue;
                }
            }
            // A machine away says nothing of the integration: checked when
            // it is back.
            let node = if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
                None
            } else {
                match pair_node(connection, Some(&row)) {
                    Some(node) if self.way.outbox.connected(&node) => Some(node),
                    _ => continue,
                }
            };
            {
                let mut seen = self.seen();
                seen.going.insert(row.id.clone());
                seen.tried.insert(row.id.clone(), Instant::now());
            }
            let quiet = self.every.unwrap_or_else(|| interval(&entry, entry.provider_of(Some(&row)), row.auth_state));
            let at = checked_from(&entry, connection, &row);
            self.start(entry, row, node, at, quiet);
        }
    }

    fn start(&self, entry: Entry, row: IntegrationProfileRow, node: Option<pill_proto::NodeId>, at: IntegrationCheckedAt, quiet: Duration) {
        let way = self.way.clone();
        let seen = self.seen.clone();
        let going = Going { seen: self.seen.clone(), id: row.id.clone(), telling: false };
        let room = self.room.clone();
        let woken = self.woken.clone();
        self.under_way.spawn(async move {
            let _room = room.acquire_owned().await;
            let found = check_once(&way, &entry, &row, node.as_ref()).await;
            match found.command_at(&row.id, at) {
                Some(checked) => {
                    if let Err(why) = way.record.hub(command_id("integration-health", row.id.as_str()), Command::HubIntegrationProfileChecked(checked)).await {
                        eprintln!("pill-hub: profile {}'s health check was not kept: {why:?}", row.id);
                    }
                }
                None => {
                    // Said nothing: not checked again before its interval, or
                    // before its token endpoint may be asked again.
                    if let Found::Unknown(why) | Found::Waiting { reason: why, .. } = &found {
                        eprintln!("pill-hub: profile {}'s health check said nothing: {why}", row.id);
                    }
                    seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).quiet_until.insert(row.id.clone(), found.quiet_until(Instant::now(), quiet));
                }
            }
            drop(going);
            drop(_room);
            // A pass now tells an incident this check opened.
            woken.notify_one();
        });
    }
}

/// Where `row`, of `entry`, stands now ([`IntegrationCheckedAt`]), for a check
/// about to begin: its slug with it only where its sign-in goes by that
/// ([`super::signed_in_by_slug`]), so a check of one that stays signed in as it
/// is renamed is kept.
pub(crate) fn checked_from(entry: &Entry, connection: Option<&IntegrationConnectionRow>, row: &IntegrationProfileRow) -> IntegrationCheckedAt {
    let at = IntegrationCheckedAt::of(connection, row);
    if super::signed_in_by_slug(entry, row.provider.as_deref()) {
        at
    } else {
        at.under_any_slug()
    }
}

/// [`checked_from`], its connection read from `store`.
pub(crate) fn checked_at(store: &SqliteStore, entry: &Entry, row: &IntegrationProfileRow) -> Result<IntegrationCheckedAt, StoreError> {
    Ok(checked_from(entry, store.integration_connection_of(&row.integration_id)?.as_ref(), row))
}

/// The profile a hosted server's test names (by id or slug), as `by` (a
/// thread asking) sees it: none when it is not there or the thread does
/// not see it ([`crate::reads::thread_sees_integration_profile`]), so the
/// two read alike.
pub(crate) fn remote_test_row(store: &SqliteStore, integration: &str, named: &str, by: Option<&pill_proto::ThreadId>) -> Result<Option<IntegrationProfileRow>, StoreError> {
    let Some(row) = store.integration_profiles_of(integration)?.into_iter().find(|p| p.id.as_str() == named || p.slug == named) else { return Ok(None) };
    if let Some(thread) = by {
        if !crate::reads::thread_sees_integration_profile(store, thread, &row)? {
            return Ok(None);
        }
    }
    Ok(Some(row))
}

/// What a member's `integration.profile_test` of a hosted (`remote_mcp`)
/// server's profile found, run on the hub ([`remote_check`]: no machine
/// keeps it) and kept as a background check is: none for any other
/// runtime, which its machine checks. Asked by a thread's own
/// `integration_profile_test` (`by`), a profile the thread does not see, or
/// one of a plugin still in test, is told as one not there, before anything
/// is checked.
pub async fn manual_remote_test(way: &WayIn, args: &Value, by: Option<&pill_proto::ThreadId>) -> Result<Option<pill_proto::Output>, pill_proto::Rejected> {
    use pill_proto::{Output, Rejected};
    let Some(integration) = super::opt_text(args, "integration_id")? else { return Ok(None) };
    let integration = integration.to_lowercase();
    let Some(entry) = crate::remote_mcp_oauth::known_to(way, by).get(&integration).cloned() else { return Ok(None) };
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
        return Ok(None);
    }
    let named = super::opt_text(args, "profile_id")?.ok_or_else(|| Rejected::invalid("name the `profile_id`"))?;
    let (of, wanted, thread) = (entry.clone(), named.clone(), by.cloned());
    let (row, at) = way
        .record
        .read(move |store| {
            let Some(row) = remote_test_row(store, &of.id, &wanted, thread.as_ref())? else { return Ok(None) };
            let at = checked_at(store, &of, &row)?;
            Ok(Some((row, at)))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?
        .ok_or_else(|| Rejected::invalid(format!("{} has no profile {named:?}", entry.name())))?;
    let found = remote_check(way, &entry, &row, false).await;
    if let Some(checked) = found.command_at(&row.id, at) {
        if let Err(why) = way.record.hub(command_id("integration-tested", row.id.as_str()), Command::HubIntegrationProfileChecked(checked)).await {
            eprintln!("pill-hub: profile {}'s check could not be kept: {why:?}", row.id);
        }
    }
    Ok(Some(match found {
        Found::Ok => Output::IntegrationTested { ok: true, summary: Some(format!("{} answered as {}", entry.name(), row.slug)), error: None },
        Found::Broken { reason, .. } | Found::Unknown(reason) | Found::Waiting { reason, .. } => Output::IntegrationTested { ok: false, summary: None, error: Some(reason) },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Entry {
        super::super::catalog().get(id).unwrap_or_else(|| panic!("{id} is in the catalog")).clone()
    }

    fn probed(found: bool, ok: bool, reason: &str) -> IntegrationResult {
        IntegrationResult::Probed { found, ok, reason: (!reason.is_empty()).then(|| reason.to_owned()) }
    }

    #[test]
    fn the_jitter_is_stable_within_fifteen_percent_and_spread() {
        let base = Duration::from_secs(15 * 60);
        let mut seen = HashSet::new();
        for n in 0..200 {
            let key = format!("ipf_{n:026}");
            let one = jittered(base, &key, 7);
            assert_eq!(one, jittered(base, &key, 7), "stable for one profile in one cycle");
            assert!(one >= base.mul_f64(0.85) - Duration::from_millis(1) && one <= base.mul_f64(1.15) + Duration::from_millis(1), "{one:?}");
            seen.insert(one.as_secs());
        }
        assert!(seen.len() > 50, "spread across profiles: {}", seen.len());
    }

    #[test]
    fn intervals_are_by_kind_and_an_unhealthy_one_is_hourly() {
        assert_eq!(interval(&entry("github"), None, ProfileAuthState::Ok), LOCAL_EVERY);
        assert_eq!(interval(&entry("perplexity"), None, ProfileAuthState::Ok), SERVER_EVERY, "a stdio MCP server");
        assert_eq!(interval(&entry("notion"), None, ProfileAuthState::Ok), SERVER_EVERY, "a hosted MCP server");
        for state in [ProfileAuthState::Expired, ProfileAuthState::PermissionRevoked, ProfileAuthState::MissingBinary] {
            assert_eq!(interval(&entry("github"), None, state), UNHEALTHY_EVERY);
        }
        // Not answering lately, still usable: at its kind's own (P2-8).
        assert_eq!(interval(&entry("github"), None, ProfileAuthState::Unreachable), LOCAL_EVERY);
        assert_eq!(interval(&entry("notion"), None, ProfileAuthState::Unreachable), SERVER_EVERY);
    }

    /// A way in its site proves is a server's, an integration of one way
    /// (Resend, Figma Code Connect: CLIs) as much as one of several; a way
    /// with no site's check is its own kind's.
    #[test]
    fn a_way_in_its_site_proves_is_checked_as_a_server() {
        let every = |id: &str, provider: Option<&str>, expected: Duration| {
            for state in [ProfileAuthState::Ok, ProfileAuthState::Unreachable] {
                assert_eq!(interval(&entry(id), provider, state), expected, "{id} {provider:?} {state:?}");
            }
        };
        // RentCast's plugin ships after its check (`tests/planning.rs`).
        for probe in super::super::planning::SITE_CHECKS.iter().filter(|probe| probe.id != "rentcast" || super::super::catalog().get(probe.id).is_some()) {
            every(probe.id, probe.provider, SERVER_EVERY);
        }
        for id in ["resend", "figma-code-connect"] {
            assert_eq!(entry(id).manifest.runtime.mode, RuntimeMode::Cli, "{id}: a server by its site's check alone");
            every(id, None, SERVER_EVERY);
            // A plugin of the owner's own by the same id has no such check.
            for (built_in, folder) in [(false, None), (true, Some("/home/me/plugin".to_owned()))] {
                let mut own = entry(id);
                (own.manifest.built_in, own.package_dir) = (built_in, folder);
                assert_eq!(interval(&own, None, ProfileAuthState::Ok), LOCAL_EVERY, "{id}: built in: {built_in}");
            }
        }
        // Atlassian's hosted server: no site's check of their own.
        for id in ["jira", "confluence"] {
            every(id, None, SERVER_EVERY);
        }
        // Google's calendars sign in with OAuth.
        assert_eq!(entry("vdirsyncer").manifest.way(Some("google")).unwrap().flow, AuthFlow::OauthPkce);
        every("vdirsyncer", Some("google"), SERVER_EVERY);
        every("wp-cli", None, LOCAL_EVERY);
        every("github", None, LOCAL_EVERY);
    }

    /// When a profile is due reads its way in as its site's check does
    /// ([`Entry::provider_of`]): none for an integration of one way, the
    /// manifest's `auth.legacy_provider` for one kept from before its ways.
    #[test]
    fn a_profile_is_due_by_the_way_in_its_site_check_reads() {
        let minutes = |n: Millis| n * 60 * 1000;
        // Past a local tool's interval and its jitter, short of a server's.
        let between = minutes(20);
        let row = |id: &str| -> IntegrationProfileRow {
            serde_json::from_value(json!({
                "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": id, "name": "Work", "slug": "work", "auth_state": "ok",
                "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
            }))
            .unwrap()
        };
        for id in ["resend", "figma-code-connect", "figma", "zotero"] {
            let (entry, row) = (entry(id), row(id));
            assert_eq!(entry.provider_of(Some(&row)), None, "{id}: one way in");
            assert!(!due(&entry, &row, between, None), "{id}: not at a local tool's interval");
            assert!(due(&entry, &row, minutes(35), None), "{id}: at a server's");
        }
        assert!(due(&entry("github"), &row("github"), between, None), "a local tool's own");
        let mut calendars = entry("vdirsyncer");
        let legacy = row("vdirsyncer");
        assert!(due(&calendars, &legacy, between, None), "no way in named: no site's check");
        calendars.manifest.auth.legacy_provider = Some("nextcloud".into());
        assert_eq!(calendars.provider_of(Some(&legacy)), Some("nextcloud"));
        assert!(!due(&calendars, &legacy, between, None), "its legacy way in is its site's");
    }

    /// Scenario 2: a 503, a timeout, Uber's slow keychain and `wacli`'s
    /// locked database are transient; scenario 3: not found is a missing
    /// program; scenario 4: a TCC denial is a permission taken back.
    #[test]
    fn checks_are_classified_by_what_they_say() {
        let uber = entry("uber");
        for reason in ["https://api.example answered 503", "its test timed out after 30s", "Keychain read timed out (uber_guard)", "Error: database is locked (SQLITE_BUSY)", "its machine did not answer the check: Mac is away"] {
            assert!(matches!(classify(&uber, None, &probed(true, false, reason), false), Found::Broken { state: ProfileAuthState::Unreachable, transient: true, .. }), "{reason}");
        }
        for reason in ["HTTP 401 Unauthorized", "OAuth error: invalid_grant", "Token has expired; run aws sso login", "not logged in"] {
            assert_eq!(classify(&uber, None, &probed(true, false, reason), false), Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: reason.into() }, "{reason}");
        }
        assert!(matches!(classify(&uber, None, &probed(false, false, ""), true), Found::Broken { state: ProfileAuthState::MissingBinary, transient: false, .. }));
        let imessage = entry("imessage");
        for reason in ["Not authorized to send Apple events to Messages. (-1743)", "Full Disk Access is needed to read chat.db", "authorization denied: tcc"] {
            assert!(matches!(classify(&imessage, None, &probed(true, false, reason), true), Found::Broken { state: ProfileAuthState::PermissionRevoked, transient: false, .. }), "{reason}");
        }
        assert_eq!(classify(&uber, None, &probed(true, true, ""), true), Found::Ok);
        assert!(matches!(classify(&uber, None, &IntegrationResult::Refused { reason: "no".into() }, true), Found::Unknown(_)));
        // Words it does not know: signed out in the member's own test, a
        // passing outage in the background (unreachable on the second).
        assert_eq!(classify(&uber, None, &probed(true, false, "something else"), false), Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "something else".into() });
        assert_eq!(classify(&uber, None, &probed(true, false, "something else"), true), Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: "something else".into() });
    }

    /// P1-3: what real CLIs print, read as they mean it, in the background:
    /// the network and a closed app pass; a 401 is a status, never part of
    /// an id or a port; `expired` is a sign-in's, never a certificate's; a
    /// keychain that refused or holds no item is signed out, one slow to
    /// answer passes.
    #[test]
    fn real_cli_failures_are_read_as_they_mean_it() {
        let (gh, dia, uber, wacli) = (entry("github"), entry("dia"), entry("uber"), entry("wacli"));
        let transient: &[(&Entry, &str)] = &[
            (&gh, "error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com"),
            (&gh, "HTTP 502: Bad Gateway (https://api.github.com/user) request id 4401:5AB3:401B"),
            (&gh, "Get \"https://api.github.com/user\": dial tcp: lookup api.github.com: no such host"),
            (&gh, "Post https://api.example.com: context deadline exceeded (Client.Timeout exceeded while awaiting headers)"),
            (&gh, "dial tcp 140.82.112.6:443: connect: no route to host"),
            (&gh, "Could not connect to the endpoint URL: \"https://sts.us-east-1.amazonaws.com/\""),
            (&gh, "HTTPSConnectionPool(host='api.example.com', port=443): Max retries exceeded (Caused by NewConnectionError: Failed to establish a new connection: [Errno 111])"),
            (&gh, "TypeError: fetch failed (cause: getaddrinfo ENOTFOUND api.example.com)"),
            (&gh, "Error: getaddrinfo EAI_AGAIN api.example.com"),
            (&gh, "upstream answered 503 at port 8401"),
            (&dia, "its test tool dia_profiles failed: Dia Browser is not running. Open Dia and retry."),
            (&uber, "Keychain read timed out after 10s (uber_guard)"),
            (&wacli, "Error: database is locked (SQLITE_BUSY): another wacli sync --follow holds it"),
            (&gh, "certificate has expired or is not yet valid: x509"),
            (&gh, "unexpected output from the tool: exit status 3"),
            (&gh, "its test timed out after 401 ms"),
            (&gh, "GET https://api.example.com/v1 timed out after 401 ms"),
            (&gh, "panicked at src/foo.rs:401:5: index out of bounds"),
            (&uber, "security: SecKeychainFindGenericPassword: User interaction is not allowed. (errSecInteractionNotAllowed)"),
        ];
        for (entry, line) in transient {
            assert_eq!(classify_reason(entry, None, line, true), (ProfileAuthState::Unreachable, true), "{line}");
        }
        let signed_out: &[(&Entry, &str)] = &[
            (&gh, "HTTP 401: Bad credentials (https://api.github.com/user)"),
            (&gh, "gh: authentication required (HTTP 401): run gh auth login"),
            (&gh, "Error when retrieving token from sso: Token has expired and refresh failed"),
            (&gh, "The SSO session associated with this profile has expired or is otherwise invalid."),
            (&uber, "uber: not logged in: run `uber login`"),
            (&uber, "security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain."),
            (&uber, "keychain access denied: errSecAuthFailed (-25293)"),
            (&wacli, "Error: not linked: scan the QR code with `wacli auth`"),
            (&gh, "To get started with GitHub CLI, please run:  gh auth login"),
            (&gh, "An error occurred (InvalidClientTokenId) when calling the GetCallerIdentity operation: The security token included in the request is invalid."),
            (&gh, "Unable to locate credentials. You can configure credentials by running \"aws configure\"."),
        ];
        for (entry, line) in signed_out {
            assert_eq!(classify_reason(entry, None, line, true), (ProfileAuthState::Expired, false), "{line}");
        }
        // Flighty's 401, said without HTTP's words: a sign-in that ended,
        // in a background check as in the member's own test, never an
        // outage counted as passing.
        let flighty = entry("flighty");
        for line in ["Flighty API rejected authentication/access (401)", "Error executing tool sync_account: Flighty API rejected authentication/access (401)"] {
            assert!(!says_401(&line.to_lowercase()), "no HTTP word beside it");
            for background in [true, false] {
                for provider in [None, Some("macos_app"), Some("token")] {
                    assert_eq!(classify_reason(&flighty, provider, line, background), (ProfileAuthState::Expired, false), "{line} ({background})");
                }
            }
        }
        assert!(says_401("http 401 unauthorized") && says_401("status=401") && says_401("status code (401)"));
        assert!(!says_401("http request id 4401:5ab3") && !says_401("http port 8401") && !says_401("http req-401b") && !says_401("http x401"));
        assert!(!says_401("timed out after 401 ms") && !says_401("http panicked at src/http.rs:401:5") && !says_401("(401)"));
        assert!(sign_in_expired("token has expired") && !sign_in_expired("certificate has expired") && !sign_in_expired("the cache entry expired"));
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: a test that exits 0 but whose JSON
    /// says it is not signed in (`wacli --json auth status` on a store never
    /// linked: `{"data":{"authenticated":false}}`; `link-cli auth status`:
    /// `[{"authenticated":false}]`) fails its `test_json_match` with
    /// `expect_json_matches`' own words. That is a sign-out, in the
    /// background as in the member's own test, never a passing outage.
    #[test]
    fn a_test_json_that_says_not_signed_in_is_signed_out() {
        let (wacli, link) = (entry("wacli"), entry("stripe-link"));
        let wacli_said = pill_proto::integrations_exec::expect_json_matches(r#"{"success":true,"data":{"authenticated":false},"error":null}"#, &[("data.authenticated".to_owned(), serde_json::json!(true))].into_iter().collect()).unwrap_err();
        let link_said = pill_proto::integrations_exec::expect_json_matches(r#"[{"authenticated":false}]"#, &[("0.authenticated".to_owned(), serde_json::json!(true))].into_iter().collect()).unwrap_err();
        for background in [true, false] {
            assert_eq!(classify_reason(&wacli, None, &wacli_said, background), (ProfileAuthState::Expired, false), "{wacli_said}");
            assert_eq!(classify_reason(&link, Some("payments"), &link_said, background), (ProfileAuthState::Expired, false), "{link_said}");
            // As the machine words it, after the program's name.
            assert_eq!(classify_reason(&wacli, None, &format!("wacli: {wacli_said}"), background), (ProfileAuthState::Expired, false));
        }
        // Any other key, or a value but `true`, is not read as a sign-out by
        // its JSON alone: unknown in the background, as before.
        for line in ["its test's JSON does not say `data.region` is \"eu\"", "its test's JSON does not say `data.authenticated` is 1", "its test's JSON says nothing of `data.authenticated`", "its test did not print one JSON value"] {
            assert_eq!(classify_reason(&wacli, None, line, true), (ProfileAuthState::Unreachable, true), "{line}");
        }
    }

    /// Cloudflare (`itm_01MAH94W0M86JYTCV2CWDBTNRE`), each answer as cf
    /// 1.3.0 gave it (`job_01MAHVM8CA0REQ1GXARHFPB3M4`): `tokenValid` is
    /// false for a token turned off or run out, a sign-out in the background
    /// too; it is null when Cloudflare's API answers 500, does not answer or
    /// does not know the token, which cf does not tell apart, so the
    /// background never signs a profile out on it. Nor on `authenticated:
    /// false`: with no network, an account sign-in whose access token has run
    /// out gives it too, its sign-in still on disk (Review 2 P2-1). The
    /// member's own test fails on each, as any other.
    #[test]
    fn a_token_cloudflare_turned_off_is_signed_out_and_an_outage_never_is() {
        let cloudflare = entry("cloudflare");
        for provider in [Some("oauth"), Some("api_token"), None] {
            let expect = cloudflare.manifest.way(provider).unwrap().test_json_match;
            let said = |stdout: &str| pill_proto::integrations_exec::expect_json_matches(stdout, expect).unwrap_err();
            let off = said(r#"{"authenticated":true,"authSource":"CLOUDFLARE_API_TOKEN environment variable","tokenValid":false,"accounts":[]}"#);
            for background in [true, false] {
                assert_eq!(classify_reason(&cloudflare, provider, &off, background), (ProfileAuthState::Expired, false), "{off}");
            }
            for outage in [
                // The machine offline: the access token still good, then run out.
                r#"{"authenticated":true,"tokenValid":null}"#,
                r#"{"authenticated":false}"#,
                r#"{"authenticated":false,"error":"Not logged in","profile":{"name":"default","source":"default","overridden":false}}"#,
                r#"{"authenticated":true,"tokenValid":null,"accounts":[]}"#,
                r#"{"authenticated":true,"accounts":[]}"#,
                "<html>502 Bad Gateway</html>",
                "",
            ] {
                let why = said(outage);
                assert_eq!(classify_reason(&cloudflare, provider, &why, true), (ProfileAuthState::Unreachable, true), "{outage}: {why}");
                assert_eq!(classify_reason(&cloudflare, provider, &why, false), (ProfileAuthState::Expired, false), "{outage}: {why}");
            }
            for outage in ["its test failed: HTTP 500 Internal Server Error", "its test timed out after 60s", "its test's JSON does not say `tokenValid` is true"] {
                assert_eq!(classify_reason(&cloudflare, provider, outage, true), (ProfileAuthState::Unreachable, true), "{outage}");
            }
        }
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA` (Review 1 P1-1): `uber auth status
    /// --json` (0.1.0) asks Uber's live surfaces and says `signedIn: false`
    /// when none answered (a network blip, a timeout, a 5xx), and exits 0
    /// saying the same with no session saved at all. So its test is held to
    /// that flag, or a profile never signed in reads Connected
    /// (`itm_01MAREKCGJRKN5HHXN12PFJNND`), but the background never reads it
    /// as signed out (no sign-in again): a passing outage, as Cloudflare's.
    /// The member's own test fails on it, as any other. Only flags read from
    /// a local store (wacli's `data.authenticated`, link-cli's
    /// `0.authenticated`) sign a profile out in the background.
    #[test]
    fn ubers_test_fails_signed_out_and_its_outage_never_signs_a_profile_out() {
        let uber = entry("uber");
        let way = uber.manifest.way(None).expect("uber's way in");
        assert_eq!(way.flow, AuthFlow::BrowserSession);
        let says = |stdout: &str| pill_proto::integrations_exec::expect_json_matches(stdout, way.test_json_match);
        // As 0.1.0 prints each: never signed in, an outage, one surface up.
        let never = r#"{"ok":true,"result":{"signedIn":false,"profile":"personal","account":null,"keyStoredIn":null,"savedAt":null,"surfaces":[]},"next":[{"command":"uber login","description":"Sign in"}]}"#;
        let outage = r#"{"ok":true,"result":{"signedIn":false,"savedAt":1797800000000,"surfaces":[{"ok":false},{"ok":false},{"ok":false}]}}"#;
        assert_eq!(says(r#"{"ok":true,"result":{"signedIn":true,"savedAt":1797800000000,"surfaces":[{"ok":true},{"ok":false},{"ok":false}]}}"#), Ok(()));
        for stdout in [never, outage] {
            let why = says(stdout).unwrap_err();
            assert_eq!(classify_reason(&uber, None, &why, true), (ProfileAuthState::Unreachable, true), "{why}");
            assert_eq!(classify_reason(&uber, None, &why, false), (ProfileAuthState::Expired, false), "{why}");
        }
        // The JSON fast path stays where the flag is local: of the built-ins
        // held to a sign-in's own flag, Cloudflare's and Uber's tests ask
        // their service.
        for (id, provider, asks) in [("uber", None, true), ("wacli", None, false), ("stripe-link", Some("payments"), false), ("cloudflare", Some("oauth"), true), ("cloudflare", Some("api_token"), true)] {
            let entry = entry(id);
            let way = entry.manifest.way(provider).unwrap();
            assert_eq!(asks_the_service(way.flow, way.test_json_match), asks, "{id}");
        }
        assert_eq!(entry("wacli").manifest.way(None).unwrap().test_json_match.get("data.authenticated"), Some(&serde_json::json!(true)));
        assert_eq!(entry("stripe-link").manifest.way(Some("payments")).unwrap().test_json_match.get("0.authenticated"), Some(&serde_json::json!(true)));
    }

    /// Outlook's IMAP frontend that took a valid XOAUTH2 token but did not
    /// connect (SMTP passing with the same token) is a passing outage in
    /// the background and in the member's own test alike: counted, never a
    /// sign-out on the first failure. A token Outlook refused still is one.
    #[test]
    fn outlook_imap_authenticated_but_not_connected_is_a_passing_outage() {
        let emails = entry("emails");
        let flake = "its test failed: Account: main imap: FAIL (IMAP AUTHENTICATE XOAUTH2 failed: NO User is authenticated but not connected.), TLS smtp: OK, TLS";
        for background in [true, false] {
            assert_eq!(classify_reason(&emails, Some("outlook_oauth"), flake, background), (ProfileAuthState::Unreachable, true), "background {background}");
            let found = classify(&emails, Some("outlook_oauth"), &probed(true, false, flake), background);
            assert_eq!(found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: flake.into() }, "background {background}");
            assert!(found.command(&IntegrationProfileId::parse("ipf_00000000000000000000000000").unwrap()).is_some_and(|checked| checked.transient), "background {background}");
        }
        // Beside sign-in words it would otherwise be read by, still passing.
        assert_eq!(classify_reason(&emails, Some("outlook_oauth"), "IMAP: authentication failed: NO User is authenticated but not connected.", false), (ProfileAuthState::Unreachable, true));
        // A token Outlook refused is signed out, as before.
        assert_eq!(classify_reason(&emails, Some("outlook_oauth"), "its test failed: imap: FAIL (IMAP AUTHENTICATE XOAUTH2 failed: NO AUTHENTICATE failed.), smtp: FAIL (authentication failed)", true), (ProfileAuthState::Expired, false));
    }

    /// `itm_01MADTEDH1WT790KC5B02MKT34` (M1): the words of a sign-in that was
    /// taken are read from a word's start, so "unauthenticated but not
    /// connected" is a sign-out, in the background too.
    #[test]
    fn unauthenticated_but_not_connected_is_signed_out() {
        let emails = entry("emails");
        for background in [true, false] {
            for line in ["NO User is unauthenticated but not connected.", "Unauthenticated but not connected"] {
                assert_eq!(classify_reason(&emails, Some("outlook_oauth"), line, background), (ProfileAuthState::Expired, false), "{line} ({background})");
            }
            for line in ["Authenticated but not connected", "NO User is authenticated but not connected.", "(authenticated but not connected)", "unauthenticated but not connected; then: authenticated but not connected"] {
                assert_eq!(classify_reason(&emails, Some("outlook_oauth"), line, background), (ProfileAuthState::Unreachable, true), "{line} ({background})");
            }
        }
    }

    /// N1: a token Outlook refused, in IMAP's words or SMTP's alone, is a
    /// sign-out in the background as in the member's own test. An
    /// AUTHENTICATE cut off by an outage is not, nor the flake beside it.
    #[test]
    fn a_token_outlook_refused_is_signed_out_in_the_background_too() {
        let emails = entry("emails");
        for background in [true, false] {
            for line in [
                "its test failed: Account: main imap: FAIL (IMAP AUTHENTICATE XOAUTH2 failed: NO AUTHENTICATE failed.), TLS smtp: OK, TLS",
                "imap: FAIL (NO AUTHENTICATE failed.), smtp: FAIL (timed out)",
                "AUTHENTICATE failed.",
                "its test failed: imap: OK, TLS smtp: FAIL (535 5.7.3 Authentication unsuccessful [AM0PR01CA0001.eurprd01.prod.example.com])",
                "(535, b'5.7.3 Authentication unsuccessful')",
            ] {
                assert_eq!(classify_reason(&emails, Some("outlook_oauth"), line, background), (ProfileAuthState::Expired, false), "{line} ({background})");
            }
            for line in [
                "AUTHENTICATE failed: connection reset by peer",
                "IMAP AUTHENTICATE XOAUTH2 failed: timed out",
                "imap: FAIL (NO User is authenticated but not connected.), smtp: FAIL (535 5.7.3 Authentication unsuccessful)",
            ] {
                assert_eq!(classify_reason(&emails, Some("outlook_oauth"), line, background), (ProfileAuthState::Unreachable, true), "{line} ({background})");
            }
        }
    }

    /// N2: `tcc` is macOS's only as a word of its own or in Apple's names,
    /// never inside an account's name, an email address or a host.
    #[test]
    fn tcc_inside_a_name_or_an_address_is_no_permission_denied() {
        let (emails, imessage, docker) = (entry("emails"), entry("imessage"), entry("docker"));
        assert_eq!(docker.manifest.way(None).unwrap().flow, AuthFlow::None);
        for name in ["acme-tcc", "tcc_mail", "mytccbox", "tcc@example.com", "me@tcc.example", "me.tcc@example.com", "tcc+news@example.com", "imap.tcc.example"] {
            let outage = format!("Account: {name} imap: FAIL (timed out)");
            assert_eq!(classify_reason(&emails, Some("outlook_oauth"), &outage, true), (ProfileAuthState::Unreachable, true), "{outage}");
            assert_eq!(classify_reason(&docker, None, &outage, true), (ProfileAuthState::Unreachable, true), "{outage}");
            let refused = format!("Account: {name} imap: FAIL (authentication failed)");
            assert_eq!(classify_reason(&emails, Some("outlook_oauth"), &refused, true), (ProfileAuthState::Expired, false), "{refused}");
        }
        for line in ["authorization denied: tcc", "Refused by TCC.", "(TCC) no", "tccd refused the request", "could not open /Library/Application Support/com.apple.TCC/TCC.db", "missing kTCCServiceCalendar"] {
            for entry in [&imessage, &emails, &docker] {
                assert_eq!(classify_reason(entry, None, line, true), (ProfileAuthState::PermissionRevoked, false), "{line}");
            }
        }
    }

    /// Scenario 4: neither a permission taken back, a missing program, an
    /// outage, a QR link nor an extension's pairing is signed in again by
    /// the assistant; only a sign-in found ended, of a way a person can do
    /// again.
    #[test]
    fn only_an_ended_browser_or_device_sign_in_may_be_made_again() {
        assert!(auto_reauth_eligible(Some(AuthFlow::BrowserSession), ProfileAuthState::Expired));
        assert!(auto_reauth_eligible(Some(AuthFlow::DeviceCode), ProfileAuthState::Expired));
        for state in [ProfileAuthState::PermissionRevoked, ProfileAuthState::MissingBinary, ProfileAuthState::Unreachable, ProfileAuthState::Locked] {
            assert!(!auto_reauth_eligible(Some(AuthFlow::BrowserSession), state), "{state:?}");
        }
        for flow in [AuthFlow::QrCode, AuthFlow::ExtensionPair, AuthFlow::LocalPermission, AuthFlow::SessionVault, AuthFlow::OauthPkce, AuthFlow::RemoteMcpOauth, AuthFlow::ApiKeyGuided] {
            assert!(!auto_reauth_eligible(Some(flow), ProfileAuthState::Expired), "{flow:?}");
        }
        assert_eq!(profile_gates("uber", "home"), ["integration.auto_reauth:uber:home".to_owned(), "integration.auto_reauth:uber".to_owned()]);
    }

    fn probe_of(id: &str) -> IntegrationOp {
        plan_probe(&entry(id), None, 5_000).unwrap_or_else(|why| panic!("{id}: {why}"))
    }

    /// Scenario 9: a background check never calls a metered API
    /// (Perplexity's search, Google Places' autocomplete) or starts
    /// Blender's session; the member's own test still runs it whole.
    #[test]
    fn a_background_check_spends_nothing_and_starts_nothing_heavy() {
        let IntegrationOp::Probe { mcp, .. } = probe_of("perplexity") else { panic!("a probe") };
        assert!(mcp.as_ref().is_some_and(|mcp| mcp.tool.is_some()), "the member's test calls its search tool");
        let IntegrationOp::Probe { run, mcp, expect_json, .. } = background_op(&entry("perplexity"), probe_of("perplexity")) else { panic!("a probe") };
        assert_eq!(mcp, Some(McpProbe { tool: None }), "the free handshake alone");
        assert!(run.argv.is_empty() && expect_json.is_empty());
        let IntegrationOp::Probe { run, .. } = probe_of("google-places") else { panic!("a probe") };
        assert!(!run.argv.is_empty(), "the member's test searches");
        let IntegrationOp::Probe { run, mcp, cleanup_args, .. } = background_op(&entry("google-places"), probe_of("google-places")) else { panic!("a probe") };
        assert!(run.argv.is_empty() && mcp.is_none() && cleanup_args.is_empty(), "its program and secrets alone");
        let IntegrationOp::Probe { run, cleanup_args, mcp, http, .. } = background_op(&entry("blender"), probe_of("blender")) else { panic!("a probe") };
        assert!(run.argv.is_empty() && cleanup_args.is_empty() && mcp.is_none() && http.is_none(), "found, never started");
        assert_eq!(background_op(&entry("github"), probe_of("github")), probe_of("github"), "any other as planned");
    }

    /// Wave 4C: a permission macOS has not asked for yet is never one taken
    /// back, in the background or in the member's own check, whatever pane
    /// or permission its words name; one refused still is.
    #[test]
    fn a_permission_not_asked_for_yet_is_not_checked_never_revoked() {
        // By either app a node runs in: Pill.app is Pill, PillNode.app Pill Node.
        for app in ["Pill Node", "Pill"] {
            for id in ["apple-calendar", "apple-reminders", "apple-notes"] {
                for background in [true, false] {
                    for what in ["access to your calendars", "access to your reminders", "permission to control Notes", "access to your calendars yet (System Settings › Privacy & Security › Calendars)"] {
                        let said = format!("{app} {} {what} yet: check again from its setup, then choose Allow on this Mac's screen", pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED);
                        assert_eq!(classify_reason(&entry(id), None, &said, background), (ProfileAuthState::Unchecked, false), "{id}: {said}");
                    }
                    let refused = format!("{app} needs permission to control Notes: open System Settings › Privacy & Security › Automation, turn on Notes under {app}, then check again");
                    assert_eq!(classify_reason(&entry(id), None, &refused, background), (ProfileAuthState::PermissionRevoked, false), "{id}: {refused}");
                }
            }
        }
        assert!(!ProfileAuthState::Unchecked.unhealthy() && !ProfileAuthState::Unchecked.usable(), "no incident, and used by nobody");
        assert_ne!(classify_reason(&entry("github"), None, "gh has not asked for a token: not logged in", false).0, ProfileAuthState::Unchecked, "a machine's permission alone");
    }

    /// What is metered is the manifest's to say (`auth.test_metered`), not
    /// a list in the hub: the built-in catalog marks exactly the two that
    /// were, one marked is held to its free part, one not (or no longer)
    /// marked runs as planned.
    #[test]
    fn a_metered_test_is_the_manifests_to_say() {
        let metered: Vec<&str> = super::super::catalog().iter().filter(|entry| entry.manifest.auth.test_metered).map(|entry| entry.id.as_str()).collect();
        assert_eq!(metered, ["exa", "google-places", "perplexity"], "the built-ins that call a metered API in their test");
        let mut github = entry("github");
        assert!(!github.manifest.auth.test_metered, "left out, not metered");
        let planned = probe_of("github");
        assert!(matches!(&planned, IntegrationOp::Probe { run, .. } if !run.argv.is_empty()), "its test runs `api user`");
        assert_eq!(background_op(&github, planned.clone()), planned, "probed as planned");
        github.manifest.auth.test_metered = true;
        let IntegrationOp::Probe { run, cleanup_args, expect_json, .. } = background_op(&github, planned) else { panic!("a probe") };
        assert!(run.argv.is_empty() && cleanup_args.is_empty() && expect_json.is_empty(), "marked metered: its program and secrets alone");
        let mut places = entry("google-places");
        places.manifest.auth.test_metered = false;
        assert_eq!(background_op(&places, probe_of("google-places")), probe_of("google-places"), "no longer marked: probed as planned");
    }

    /// A hosted (`remote_mcp`) server's metered test is held as a node's
    /// is: an API key's background check calls nothing and says nothing
    /// (it is proved only by its billed check call); the member's own test
    /// runs it; one not marked, or an OAuth sign-in (it calls no tool),
    /// runs as planned.
    #[test]
    fn a_hosted_servers_metered_test_is_never_called_in_the_background() {
        let mut keyed = entry("browser-use-cloud");
        assert_eq!(keyed.manifest.runtime.mode, RuntimeMode::RemoteMcp);
        let auth = super::super::remote_mcp_auth(&keyed, None).expect("its way in");
        assert!(auth.api_key.is_some(), "signs in with an API key");
        assert_eq!(remote_metered_hold(&keyed, &auth, true), None, "not marked: checked as planned");
        keyed.manifest.auth.test_metered = true;
        assert!(matches!(remote_metered_hold(&keyed, &auth, true), Some(Found::Unknown(why)) if why.contains("metered")), "marked: nothing called, nothing said");
        assert_eq!(remote_metered_hold(&keyed, &auth, false), None, "the member's own test runs it");
        let mut oauth = entry("notion");
        assert_eq!(oauth.manifest.runtime.mode, RuntimeMode::RemoteMcp);
        oauth.manifest.auth.test_metered = true;
        let auth = super::super::remote_mcp_auth(&oauth, None).expect("its way in");
        assert!(auth.api_key.is_none(), "an OAuth sign-in");
        assert_eq!(remote_metered_hold(&oauth, &auth, true), None, "renewed and listed, no tool called");
    }

    /// A metered test's background check that passed (its program, secrets
    /// and free handshake alone) never heals a profile found signed out: it
    /// says nothing, so it stays signed out until the member's own test
    /// passes. One good passes as it did; one not metered heals; a failure
    /// is as found.
    #[test]
    fn a_metered_background_pass_never_heals_a_signed_out_profile() {
        let (exa, github) = (entry("exa"), entry("github"));
        assert!(exa.manifest.auth.test_metered && !github.manifest.auth.test_metered);
        assert!(matches!(hold_metered_ok(&exa, ProfileAuthState::Expired, Found::Ok), Found::Unknown(why) if why.contains("metered")));
        assert_eq!(hold_metered_ok(&exa, ProfileAuthState::Ok, Found::Ok), Found::Ok);
        assert_eq!(hold_metered_ok(&github, ProfileAuthState::Expired, Found::Ok), Found::Ok);
        let missing = Found::Broken { state: ProfileAuthState::MissingBinary, transient: false, reason: "exa-mcp-server is not installed on that machine".into() };
        assert_eq!(hold_metered_ok(&exa, ProfileAuthState::Expired, missing.clone()), missing);
    }

    /// A tool that signs in with nothing (Burp Suite's `none`) is never
    /// signed out by what its check says: a machine's permission denied is
    /// one, anything else is not reached (passing in the background, and on
    /// a passing outage's words).
    #[test]
    fn a_tool_that_signs_in_with_nothing_is_never_signed_out() {
        let burp = entry("burp-suite");
        assert_eq!(burp.manifest.way(None).map(|way| way.flow), Ok(AuthFlow::None));
        let wacli_said = r#"its test's JSON does not say `data.authenticated` is true"#;
        for line in [
            "HTTP 401 Unauthorized",
            "Error: not logged in",
            "authentication failed: invalid api key",
            "Token has expired; sign in again",
            wacli_said,
            "security: SecKeychainSearchCopyNext: The specified item could not be found in the keychain.",
            "something else",
        ] {
            assert_eq!(classify_reason(&burp, None, line, true), (ProfileAuthState::Unreachable, true), "{line}");
            assert_eq!(classify_reason(&burp, None, line, false), (ProfileAuthState::Unreachable, false), "{line}");
        }
        for background in [true, false] {
            assert_eq!(classify_reason(&burp, None, "Burp's REST API at http://127.0.0.1:1337: connection refused", background), (ProfileAuthState::Unreachable, true));
            assert_eq!(classify_reason(&burp, None, "Operation not permitted: Full Disk Access is needed", background), (ProfileAuthState::PermissionRevoked, false));
        }
    }

    /// An app or server of the member's own that is closed (ComfyUI's, Burp
    /// Suite's, by what each check really says) is a passing outage in the
    /// member's own test too, as it is for a tool that signs in. By design:
    /// one failure is told by the test itself and kept as the profile's last
    /// error, and the profile stays usable; the second in a row, the next
    /// background check's at the latest, makes it `unreachable`
    /// (`pill_record`'s `health_found`), and one incident.
    #[test]
    fn a_members_own_server_that_is_closed_is_a_passing_outage() {
        let comfy_said = r#"{"schema": "envelope/1", "type": "envelope", "ok": false, "command": "system-stats", "version": "1.32.0", "where": "local", "data": null, "error": {"code": "server_not_running", "message": "could not reach ComfyUI during system-stats: <urlopen error [Errno 111] Connection refused>", "hint": "run `comfy launch` to start a local server; if you have not installed ComfyUI yet, run `comfy install` first", "details": null}}"#;
        let (comfy, burp) = (entry("comfyui"), entry("burp-suite"));
        assert_eq!(comfy.manifest.way(None).map(|way| way.flow), Ok(AuthFlow::None));
        let closed = IntegrationResult::Probed { found: true, ok: false, reason: Some(pill_proto::integrations_exec::local_app_closed("127.0.0.1:9876")) };
        let IntegrationResult::Probed { reason: Some(burp_said), .. } = super::super::app_named(&burp, closed) else { panic!("a reason") };
        assert_eq!(burp_said, "Burp Suite is not running, or its server is off: nothing answers at 127.0.0.1:9876. Open it there, then test again");
        for background in [true, false] {
            assert_eq!(classify_reason(&comfy, None, comfy_said, background), (ProfileAuthState::Unreachable, true));
            assert_eq!(classify_reason(&burp, None, &burp_said, background), (ProfileAuthState::Unreachable, true));
        }
        // Usable while it is so, and looked at again as soon as a healthy one.
        assert!(ProfileAuthState::Unreachable.usable());
        assert_eq!(interval(&comfy, None, ProfileAuthState::Ok), LOCAL_EVERY);
        assert_eq!(interval(&comfy, None, ProfileAuthState::Unreachable), LOCAL_EVERY);
        // Any other answer is left as it is.
        let other = IntegrationResult::Probed { found: true, ok: false, reason: Some("its server exited before answering".into()) };
        assert_eq!(super::super::app_named(&burp, other.clone()), other);
    }

    /// Real lines: Microsoft Sentinel's, Zoho Cliq's, Dropbox Sign's and
    /// Shopify's sign-in gone are signed out; Nextcloud's address not reached
    /// is a passing outage, in the background as in the member's own test.
    #[test]
    fn real_sign_in_ended_and_unreached_lines_are_read_as_they_mean_it() {
        let signed_out: &[(&str, &str)] = &[
            ("microsoft-sentinel", "its MCP server did not start: Azure credentials not found. Run `az login`, or set AZURE_TENANT_ID, AZURE_CLIENT_ID and AZURE_CLIENT_SECRET."),
            ("zoho-cliq", "Zoho Cliq refused the sign-in (oauthtoken_invalid): sign in again in Settings, Integrations"),
            ("dropbox-sign", "Dropbox Sign refused the API key (401 unauthorized): paste a new one in Settings, Integrations"),
            ("shopify", "Error: Authorization is required to continue, but the current environment does not support interactive prompts."),
            ("shopify", "Error: No stored app authentication found for acme-store.myshopify.com"),
        ];
        let unreached: &[(&str, &str)] = &[("nextcloud-files", "its test tool nc_webdav_list_directory failed: could not reach Nextcloud at https://files.example.org after 3 tries")];
        for background in [true, false] {
            for (id, line) in signed_out {
                assert_eq!(classify_reason(&entry(id), None, line, background), (ProfileAuthState::Expired, false), "{id}: {line}");
            }
            for (id, line) in unreached {
                assert_eq!(classify_reason(&entry(id), None, line, background), (ProfileAuthState::Unreachable, true), "{id}: {line}");
            }
        }
        // Its wrong password stays a sign-out.
        assert_eq!(classify_reason(&entry("nextcloud-files"), None, "its test tool nc_webdav_list_directory failed: Authentication failed for admin (HTTP 401)", true), (ProfileAuthState::Expired, false));
    }

    /// A hosted server's API key signed out in the background says what the
    /// member's own test said: a key the test refused and let go keeps the
    /// test's words; no key kept says to paste it again; a key kept for
    /// another address says so; a key refused says it was refused.
    #[test]
    fn a_hosted_keys_background_sign_out_says_what_its_test_said() {
        let name = entry("browser-use-cloud").name().to_owned();
        let refused = crate::remote_mcp_key::refused_words(&name);
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Expired, Some(refused.as_str()), NOT_SIGNED_IN), refused, "the test's cause kept");
        let not_kept = crate::remote_mcp_key::not_kept_words(&name);
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Ok, None, NOT_SIGNED_IN), not_kept);
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Ok, Some("an old reason"), NOT_SIGNED_IN), not_kept, "only a profile signed out keeps why");
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Expired, Some("  "), NOT_SIGNED_IN), not_kept);
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Expired, None, NOT_SIGNED_IN), not_kept);
        for said in ["https://api.browser-use.com/v3/mcp answered 401 (401), renewed or not", "its token was refused, and nothing renews it"] {
            assert_eq!(key_signed_out_words(&name, ProfileAuthState::Ok, None, said), refused, "{said}");
            assert_eq!(key_signed_out_words(&name, ProfileAuthState::Expired, Some("API key cleared"), said), refused, "{said}");
        }
        assert_eq!(key_signed_out_words(&name, ProfileAuthState::Ok, None, "it is signed in for another server than the profile names"), crate::remote_mcp_key::KEPT_ELSEWHERE);
        assert!(refused.starts_with(&name) && not_kept.contains(&name));
    }

    /// A first test's passing failure, for each of these, is a passing
    /// outage in the member's own test too, never a sign-out.
    const FIRST_TEST_OUTAGES: &[(&str, &str)] = &[
        ("argocd", "FATA[0010] rpc error: code = Unavailable desc = connection error: desc = \"transport: Error while dialing: dial tcp 10.0.0.5:443: connect: connection refused\""),
        ("confluence", "Error: GET https://acme.atlassian.net/wiki/rest/api/space failed: 503 Service Unavailable"),
        ("dependency-track", "its test tool get_projects failed: fetch failed (cause: connect ECONNREFUSED 127.0.0.1:8081)"),
        ("grafana", "Get \"https://grafana.example.org/api/health\": context deadline exceeded (Client.Timeout exceeded while awaiting headers)"),
        ("openbao", "Error checking seal status: Get \"https://bao.example.org:8200/v1/sys/seal-status\": dial tcp: lookup bao.example.org: no such host"),
        ("proxmox", "could not reach https://pve.example.org:8006/api2/json/version: connection timed out"),
        ("splunk", "https://splunk.example.org:8089/services/mcp answered 503"),
        ("shopify", "Error: request to https://acme-store.myshopify.com/admin/api/2025-01/graphql.json failed, reason: getaddrinfo EAI_AGAIN acme-store.myshopify.com"),
        ("dia", "its test tool dia_profiles failed: Dia Browser is not running. Open Dia and retry."),
    ];

    /// A server whose certificate is not trusted, or that nothing connects
    /// to, never saw the key: a passing outage, never a sign-out. A key it
    /// refused stays one, a certificate's words beside it or not.
    #[test]
    fn a_tls_or_connect_failure_is_unreachable_and_a_refused_key_still_a_sign_out() {
        let unreached = [
            "its test tool get_current_user failed: Error executing tool get_current_user: Could not reach DefectDojo at https://localhost:3448 (ConnectError). Check DEFECTDOJO_URL, network access and TLS settings.",
            "its test tool get_current_user failed: httpx.ConnectError: All connection attempts failed",
            "its test tool get_current_user failed: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: self-signed certificate (_ssl.c:1032)",
            "its test failed: self-signed certificate in certificate chain",
            "its test failed: unable to verify the first certificate",
            "its test failed: UNABLE_TO_VERIFY_LEAF_SIGNATURE",
            "its test failed: remote error: tls handshake failure",
            "its test failed: Get \"https://dojo.example.com/api/v2/\": tls: failed to verify certificate: x509: certificate signed by unknown authority",
            "its test failed: certificate has expired",
            "its test failed: Hostname mismatch, certificate is not valid for 'dojo.example.com'",
            "its test failed: curl: (7) Failed to connect to dojo.example.com port 443",
            "its test failed: curl: (28) Failed to connect to https://dojo.example.com port 443 after 401 ms",
            "its test failed: https://dojo.example.com timed out after 401 ms",
            "its test failed: error:0A000418:SSL routines::tlsv1 alert unknown ca",
            "its test failed: remote error: tls: unknown CA",
            "its test failed: remote error: tls: unknown certificate authority",
            "its test failed: invalid peer certificate: UnknownIssuer",
            "its test failed: Hostname/IP does not match certificate's altnames: Host: dojo.example.com",
            "its test failed: Cannot connect to host dojo.example.com:443 ssl:default",
            "its test failed: the site could not be reached: operation failed",
            "its test failed: Could not connect to the endpoint URL: \"https://dojo.example.com/\"",
        ];
        let refused = [
            "its test tool get_current_user failed: Error executing tool get_current_user: DefectDojo answered HTTP 401",
            "its test tool get_current_user failed: Error executing tool get_current_user: 401 Unauthorized",
            "its test failed: Authentication failed (HTTP 403)",
            "its test failed: Unauthorized (the server's self-signed certificate was accepted)",
            "Failed to connect to MCP server: HTTP 401",
            "Failed to connect to MCP server: HTTP/1.1 401",
            "could not connect: status_code=401",
            "unable to connect: {\"statusCode\": 401}",
            "failed to connect (401 status)",
            "failed to connect: error 401",
            "failed to connect: 401 error",
            "failed to connect: (401) error",
            "failed to connect: 401: error",
            "failed to connect: 401-error",
            "failed to connect: \"401\" error",
            "failed to connect: 401 Client Error for url: https://dojo.example.com/api/v2/",
            "Failed to connect to MCP server: Error: 401",
        ];
        let dojo = entry("defectdojo");
        for background in [true, false] {
            for line in unreached {
                assert_eq!(classify_reason(&dojo, None, line, background), (ProfileAuthState::Unreachable, true), "{line}");
            }
            for line in refused {
                assert_eq!(classify_reason(&dojo, None, line, background), (ProfileAuthState::Expired, false), "{line}");
            }
        }
        // A 403 with no other word, in the member's own test: not to use until one passes, a connection's words beside
        // it or not. In the background, and beside a rate limit's words, it signs nobody out.
        for line in [
            "its test failed: DefectDojo answered HTTP 403",
            "Failed to connect to MCP server: HTTP 403",
            "failed to connect: 403 error",
            // "try again" of a refused key, not of a passing block.
            "HTTP 403: Your key was rejected. Check it and try again.",
            "HTTP 403: Your key was rejected. Paste it and try again in Settings.",
            "HTTP 403: Your key was rejected. Copy it and try again in 1Password.",
            "HTTP 403: Your key was rejected. Please try again in your secondary account.",
        ] {
            assert_eq!(classify_reason(&dojo, None, line, false), (ProfileAuthState::Expired, false), "{line}");
            assert_eq!(classify_reason(&dojo, None, line, true), (ProfileAuthState::Unreachable, true), "{line}");
        }
        for background in [true, false] {
            for line in [
                "gh: You have exceeded a secondary rate limit. Wait a few minutes before you try again. (HTTP 403)",
                "its test failed: HTTP 403: API rate limit exceeded",
                "its test failed: {\"code\": 403, \"reason\": \"rateLimitExceeded\"}",
                "its test failed: HTTP 403 (rate-limit reached)",
                "its test failed: HTTP 403: rate_limit_exceeded",
                "its test failed: HTTP 403: Too Many Requests",
                "its test failed: HTTP 403: blocked, try again later",
                "its test failed: HTTP 403: blocked, try again in 30s",
                "its test failed: HTTP 403: blocked. Please try again in a few minutes.",
                "its test failed: HTTP 403: blocked, try again after 10 minutes",
                "its test failed: HTTP 403: blocked, try again shortly",
                "its test failed: HTTP 403: blocked, try again in a couple of minutes.",
                "its test failed: HTTP 403: temporarily blocked. Please try again.",
                // A 429 is a passing outage by itself.
                "its test failed: HTTP 429",
                "its test failed: 429",
                "its test failed: 429 Too Many Requests",
                "its test failed: Request failed with status code 429",
                "its test failed: requests.exceptions.HTTPError: 429 Client Error for url: https://dojo.example.com/api/v2/",
                "its test failed: DefectDojo refused the request (429)",
                "https://dojo.example.com/mcp answered 429",
                "its test tool get_projects failed: upstream 429",
                "its test tool get_projects failed: the status is 429",
                "https://dojo.example.com/mcp responded 429",
                "https://dojo.example.com/mcp responded with a 429",
                "429: slow down",
                "its test tool get_projects failed: Error executing tool get_projects: 429: slow down",
                "its test tool get_projects failed: APIError: 429 {\"detail\": \"slow down\"}",
                // A batch's or a line's number beside "error" is no answer.
                "batch 401 error: connection reset by peer",
                "line 401 error: could not read the reply; connection reset",
                "its test failed: sync.py, line 401: error: connection reset by peer",
            ] {
                assert_eq!(classify_reason(&dojo, None, line, background), (ProfileAuthState::Unreachable, true), "{line}");
            }
            // A refused key stays one, a rate limit's words beside it or not.
            for line in ["its test failed: HTTP 401: too many requests with a bad key", "its test failed: Invalid API key (HTTP 403), try again", "its test failed: HTTP 429: invalid api key"] {
                assert_eq!(classify_reason(&dojo, None, line, background), (ProfileAuthState::Expired, false), "{line}");
            }
        }
        // A number that is no status is no rate limit.
        for line in ["its test failed: project 429 not found", "its test failed: https://dojo.example.com/projects/429 not found", "its test failed: request 4291 refused", "its test failed: 429 items not found", "Error: 429 items not found", "its test failed: line 429: unexpected token"] {
            assert_eq!(classify_reason(&dojo, None, line, false), (ProfileAuthState::Expired, false), "{line}");
        }
    }

    /// "unknown ca" is a certificate's only as TLS says it: a calendar or a
    /// category the tool does not know is no outage in the member's own test.
    #[test]
    fn an_unknown_calendar_is_no_unknown_ca() {
        for line in ["its test failed: Unknown calendar", "its test failed: unknown category", "its test failed: unknown campaign", "its test failed: unknown capability"] {
            assert_eq!(classify_reason(&entry("defectdojo"), None, line, false), (ProfileAuthState::Expired, false), "{line}");
        }
    }

    #[test]
    fn a_status_is_an_answer_only_right_beside_https_words() {
        for said in ["http 401", "(http 401)", "http/1.1 401 x", "http/2 401", "status=401", "status_code: 401", "\"statuscode\":401", "code (401)", "401 status", "401 http error", "error 401", "error: 401", "error (401)", "401 error", "failed: 401 error: no", "401 client error", "(401) error", "401: error", "401-error", "\"401\" error", "batch: 401 error", "deadline 401 error"] {
            assert!(answered(said, "401"), "{said}");
        }
        for said in ["timed out after 401 ms", "https://a.example.com timed out after 401 ms", "http://a.example.com:401/x", "http panicked at src/http.rs:401:5", "request id 4401:5ab3:401b", "barcode 401", "(401)", "http 4010", "http 403", "connecterror 401", "error after 401 ms", "401 errors", "dial a.example.com:401 error connecting", "batch 401 error", "line 401: error", "row #401 error", "item (401) error", "req-401-error", "http 401-b", "401: http://a.example.com", "401 -- - error", ""] {
            assert!(!answered(said, "401"), "{said}");
        }
    }

    #[test]
    fn a_wait_is_an_amount_of_time_only() {
        for said in [
            "in 30s", "in 30 seconds.", "in 1m30s", "in 5 minute(s)", "in 5-10 minutes", "in about 1.5 hours", "in a moment", "in a while", "in the next hour", "in a couple of minutes", "after 10 minutes", "after an hour",
            "after 10:00 utc", "after 2026-12-28t10:00:00z", "shortly", "soon.",
        ] {
            assert!(says_wait(&format!("blocked, try again {said}")), "{said}");
        }
        for said in ["in 1password", "in 2 places", "in settings", "in settings in 5 minutes", "in your secondary account", "in the second account", "after the second step", "after signing in", "in 30", "with another key", "in ", ""] {
            assert!(!says_wait(&format!("refused, try again {said}")), "{said}");
        }
    }

    #[test]
    fn a_first_tests_outage_is_never_read_as_a_sign_out() {
        for (id, line) in FIRST_TEST_OUTAGES {
            for background in [true, false] {
                assert_eq!(classify_reason(&entry(id), None, line, background), (ProfileAuthState::Unreachable, true), "{id}: {line}");
            }
        }
    }

    #[test]
    fn an_alert_says_what_broke_in_words_and_as_json() {
        let alert = Alert {
            integration_id: Some("uber".into()),
            integration_name: "Uber".into(),
            profile_id: Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()),
            profile_slug: Some("home".into()),
            connection_id: None,
            account_label: "me@example.com".into(),
            state: "expired".into(),
            reason: "not logged in".into(),
            incident_epoch: 3,
            auto_reauth_eligible: true,
            auto_reauth_permitted: false,
            standing_rule_id: None,
            affected_scope: vec![HOME_SCOPE.into(), "Spring launch".into()],
        };
        let text = alert.text();
        assert!(text.starts_with("Pill's health check: Uber · me@example.com is signed out."), "{text}");
        assert!(text.contains("Affects: Personal & Home · Spring launch"), "{text}");
        assert!(text.contains("\"auto_reauth_eligible\":true") && text.contains("\"incident_epoch\":3"), "{text}");
        assert!(text.contains(crate::runner::prompt::INTEGRATION_HEALTH_GUIDE));
        let Command::AssistantA2aSend(send) = alert.command() else { panic!("an a2a send") };
        assert_eq!(send.to, Some(A2aParty::Owner));
        assert_eq!(send.kind, A2aKind::Alert);
    }

    // ------------------------------------------- the record, end to end

    use pill_proto::assistant::A2aMessage;
    use pill_proto::command::*;
    use pill_proto::{Actor, CapabilityTier, CompartmentId, Envelope, IntegrationConnect, IntegrationProfileAdd, IntegrationProfileGrant, IntegrationSetAccess, IntegrationTier, Member, ProjectId};

    struct World {
        record: Record,
        clock: Arc<crate::clock::ManualClock>,
        owner: Actor,
        n: u64,
        _dir: std::path::PathBuf,
    }

    impl World {
        async fn new(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-health-{name}-{}-{}", std::process::id(), crate::now_ms()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
            let path = dir.join("record.db");
            crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
            let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
            let record = Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
            let member = record.read(|store| Ok(store.all::<Member>()?.into_iter().next().unwrap().id)).await.unwrap();
            World { record, clock, owner: Actor::Member { member }, n: 0, _dir: dir }
        }

        async fn member(&mut self, command: Command) -> pill_proto::Applied {
            self.n += 1;
            self.record.apply(Envelope::new(format!("t{}", self.n), self.owner.clone(), command)).await.unwrap_or_else(|why| panic!("refused: {why}"))
        }

        async fn hub(&mut self, command: Command) {
            self.n += 1;
            self.record.hub(format!("h{}", self.n), command).await.unwrap_or_else(|why| panic!("refused: {why}"));
        }

        async fn made<T: std::str::FromStr>(&mut self, command: Command) -> T {
            match self.member(command).await.output {
                pill_proto::Output::Created { row } => row.id.parse().ok().unwrap(),
                other => panic!("nothing made: {other:?}"),
            }
        }

        async fn row(&self, id: &IntegrationProfileId) -> IntegrationProfileRow {
            let id = id.clone();
            self.record.read(move |store| Ok(store.find::<IntegrationProfileRow>(id.as_str())?.unwrap())).await.unwrap()
        }

        async fn told(&self) -> Vec<A2aMessage> {
            self.record.read(|store| store.all::<A2aMessage>()).await.unwrap().into_iter().filter(|m| m.from == A2aParty::Hub && m.kind == A2aKind::Alert).collect()
        }

        async fn alert(&self, id: &IntegrationProfileId) -> Option<Result<Alert, &'static str>> {
            let row = self.row(id).await;
            let now = self.record.now();
            self.record.read(move |store| profile_alert(store, &row, "Uber", Some(AuthFlow::BrowserSession), now)).await.unwrap()
        }

        async fn checked(&mut self, id: &IntegrationProfileId, found: Found) {
            let checked = found.command(id).expect("kept");
            self.hub(Command::HubIntegrationProfileChecked(checked)).await;
        }
    }

    /// Uber connected, with its `Home` profile given to Personal & Home, an
    /// open project and a sealed compartment's project.
    async fn uber(w: &mut World) -> (IntegrationProfileId, ProjectId) {
        w.member(Command::IntegrationConnect(IntegrationConnect { integration_id: "uber".into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() })).await;
        let home: IntegrationProfileId = w
            .made(Command::IntegrationProfileAdd(IntegrationProfileAdd {
                start_unchecked: false,
                integration_id: "uber".into(),
                name: "Home".into(),
                slug: None,
                account_label: "me@example.com".into(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::Standard,
                git: None,
                provider: None,
                fields: Default::default(),
            }))
            .await;
        let launch: ProjectId = w.made(serde_json::from_value(json!({ "name": "project.create", "args": { "name": "Spring launch" } })).unwrap()).await;
        let client: ProjectId = w.made(serde_json::from_value(json!({ "name": "project.create", "args": { "name": "Client Zephyr" } })).unwrap()).await;
        let sealed: CompartmentId = w.made(Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })).await;
        w.member(Command::ProjectSetCompartment(ProjectSetCompartment { project: client.clone(), compartment: Some(sealed) })).await;
        for place in [IntegrationPlace::Home, IntegrationPlace::Project { project: launch }, IntegrationPlace::Project { project: client.clone() }] {
            w.member(Command::IntegrationSetAccess(IntegrationSetAccess {
                place,
                integration_id: "uber".into(),
                all_profiles: false,
                max_capability_tier: CapabilityTier::Standard,
                profiles: vec![IntegrationProfileGrant { profile: home.clone(), max_capability_tier: CapabilityTier::Standard, from_git_account: None }],
                runtime: None,
            }))
            .await;
        }
        w.checked(&home, Found::Ok).await;
        (home, client)
    }

    /// What a sign-in reaches is said past another integration's policy that
    /// does not read; its own that does not is an error, never nothing given.
    #[test]
    fn what_a_profile_reaches_is_said_past_another_integrations_policy() {
        use super::super::tests::Unread;
        let w = Unread::new("health-scope-past", &["github", "docker"]);
        let row = w.profiles("github").remove(0);
        let scope = || profile_scope(&w.store, &row);
        assert_eq!(scope().unwrap(), ["Ops"], "the premise");
        w.spoiled(Unread::POLICIES, "docker", || assert_eq!(scope().unwrap(), ["Ops"], "another's"));
        w.spoiled(Unread::POLICIES, "github", || assert!(scope().is_err(), "its own"));
        w.refused_without(Unread::POLICIES, scope);
    }

    /// Scenario 1: a sign-in found ended by a check is told to the owner's
    /// assistant by Pill once (never an ask raised by the hub), and a hub
    /// started again tells it no more. Scenario 8: what it affects names
    /// Personal & Home and the open project, never the sealed one.
    #[tokio::test]
    async fn an_ended_sign_in_is_told_to_the_owners_assistant_once_and_never_names_a_sealed_project() {
        let mut w = World::new("told").await;
        let (home, client) = uber(&mut w).await;
        assert!(w.alert(&home).await.is_none(), "good: nothing to tell");
        w.checked(&home, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        let Some(Ok(alert)) = w.alert(&home).await else { panic!("an incident to tell") };
        assert_eq!(alert.affected_scope, vec![HOME_SCOPE.to_owned(), "Spring launch".to_owned()]);
        assert!((alert.auto_reauth_eligible, alert.auto_reauth_permitted, alert.incident_epoch) == (true, false, 1));
        tell_profile(&w.record, &home, "Uber".into(), Some(AuthFlow::BrowserSession)).await;
        let told = w.told().await;
        assert_eq!(told.len(), 1, "told once");
        assert_eq!((&told[0].to, told[0].kind), (&A2aParty::Owner, A2aKind::Alert));
        for leak in ["Client Zephyr", client.as_str(), "client-zephyr"] {
            assert!(!told[0].text.contains(leak), "a sealed project is never named: {leak}");
        }
        assert!(told[0].text.contains("Spring launch") && told[0].text.contains("\"incident_epoch\":1"), "{}", told[0].text);
        let asks = w.record.read(|store| store.all::<Ask>()).await.unwrap();
        assert!(asks.is_empty(), "the hub raises no ask itself");
        assert_eq!(w.row(&home).await.health_notified_epoch, 1);
        // Started again, or told again: nothing more.
        tell_profile(&w.record, &home, "Uber".into(), Some(AuthFlow::BrowserSession)).await;
        assert!(w.alert(&home).await.is_none());
        assert_eq!(w.told().await.len(), 1);
    }

    /// Scenario 2 at the hub: a first transient failure tells nothing; the
    /// second is `unreachable`, told once, and never signed in again.
    #[tokio::test]
    async fn a_first_transient_failure_tells_nothing_and_the_second_is_unreachable() {
        let mut w = World::new("transient").await;
        let (home, _) = uber(&mut w).await;
        let slow = Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: "Keychain read timed out".into() };
        w.checked(&home, slow.clone()).await;
        assert_eq!(w.row(&home).await.auth_state, ProfileAuthState::Ok);
        assert!(w.alert(&home).await.is_none(), "the first: nothing to tell");
        w.checked(&home, slow).await;
        assert_eq!(w.row(&home).await.auth_state, ProfileAuthState::Unreachable);
        let Some(Ok(alert)) = w.alert(&home).await else { panic!("told on the second") };
        assert_eq!(alert.state, "unreachable");
        assert!(!alert.auto_reauth_eligible, "an outage is never signed in again");
    }

    /// Scenario 5: an open sign-in ask holds the message back, and so does
    /// the member's no in this incident; a new incident after it is good
    /// again is told. Scenario 7: the member's standing approval says it is
    /// permitted, and which rule.
    #[tokio::test]
    async fn an_open_or_dismissed_ask_holds_it_back_and_a_standing_approval_permits_it() {
        let mut w = World::new("held").await;
        let (home, _) = uber(&mut w).await;
        w.checked(&home, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        let raise = |title: &str| -> Command {
            serde_json::from_value(json!({ "name": "ask.raise", "args": {
                "title": title, "blocking": false,
                "brief": { "context": "Uber is signed out: rides stop until it is signed in again." },
                "parts": [{ "kind": "connect", "account": "Uber · me@example.com", "integration_id": "uber", "integration_profile": home, "required": true }],
            } }))
            .unwrap()
        };
        let ask = match w.member(raise("Sign in to Uber again")).await.output {
            pill_proto::Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        };
        assert_eq!(w.alert(&home).await, Some(Err("an ask for it is open")));
        w.member(serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": "p1", "value": { "kind": "no" } } })).unwrap()).await;
        assert_eq!(w.alert(&home).await, Some(Err("the member dismissed its ask in this incident")));
        tell_profile(&w.record, &home, "Uber".into(), Some(AuthFlow::BrowserSession)).await;
        assert!(w.told().await.is_empty(), "held back, and marked told");
        assert!(w.alert(&home).await.is_none());

        // Good again, then ended again: a new incident, told.
        w.checked(&home, Found::Ok).await;
        w.clock.advance(60_000);
        w.checked(&home, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        let Some(Ok(alert)) = w.alert(&home).await else { panic!("a new incident") };
        assert_eq!((alert.incident_epoch, alert.auto_reauth_permitted, alert.standing_rule_id.as_ref()), (2, false, None));

        // The member's standing approval, for the owner's assistant.
        w.hub(Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Owner), on_behalf: None, kind: A2aKind::Request, text: "hello".into(), urgent: false, spend: None })).await;
        let rule: RuleId = w
            .made(Command::RuleAdd(RuleAdd {
                id: None,
                scope: pill_proto::Scope::Workspace,
                role: None,
                text: "My assistant may sign Uber in again.".into(),
                origin: None,
                kind: pill_proto::RuleKind::Standing { standing: pill_proto::Standing { gate: "integration.auto_reauth:uber".into(), limits: Default::default(), per_thing: false, never: Vec::new(), notice_after_use: true } },
                private: false,
                answers: Vec::new(),
                replaces: Vec::new(),
            }))
            .await;
        let Some(Ok(alert)) = w.alert(&home).await else { panic!("still to tell") };
        assert_eq!((alert.auto_reauth_permitted, alert.standing_rule_id), (true, Some(rule)));
    }

    async fn added(w: &mut World, integration: &str, name: &str) -> IntegrationProfileId {
        w.made(Command::IntegrationProfileAdd(IntegrationProfileAdd {
            start_unchecked: false,
            integration_id: integration.into(),
            name: name.into(),
            slug: None,
            account_label: format!("{name}@client.example"),
            host: None,
            node: None,
            capability_tier: CapabilityTier::Standard,
            git: None,
            provider: None,
            fields: Default::default(),
        }))
        .await
    }

    /// P1-1: a profile given only to a sealed compartment's project is
    /// never told to the owner's assistant, who reaches no sealed work:
    /// no message, and its incident marked told; one also given to open
    /// work is told.
    #[tokio::test]
    async fn a_profile_kept_for_sealed_work_alone_is_never_told_to_the_owners_assistant() {
        let mut w = World::new("sealed-profile").await;
        let (_home, client) = uber(&mut w).await;
        let vault = added(&mut w, "uber", "Client vault").await;
        w.member(Command::IntegrationSetAccess(IntegrationSetAccess {
            place: IntegrationPlace::Project { project: client },
            integration_id: "uber".into(),
            all_profiles: false,
            max_capability_tier: CapabilityTier::Standard,
            profiles: vec![IntegrationProfileGrant { profile: vault.clone(), max_capability_tier: CapabilityTier::Standard, from_git_account: None }],
            runtime: None,
        }))
        .await;
        // The fixture's grants name its Home profile alone: the vault is
        // the sealed project's alone.
        w.checked(&vault, Found::Ok).await;
        w.checked(&vault, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        assert_eq!(w.alert(&vault).await, Some(Err("it is kept for sealed work the owner's assistant does not reach")));
        assert!(tell_profile(&w.record, &vault, "Uber".into(), Some(AuthFlow::BrowserSession)).await, "held back, so done");
        assert!(w.told().await.is_empty(), "no message names it");
        let row = w.row(&vault).await;
        assert_eq!(row.health_notified_epoch, row.health_incident_epoch, "marked told");
    }

    /// P2-1: a profile no check has found good yet (being set up) opens no
    /// incident when its first tests fail; once one passed, a failure does.
    #[tokio::test]
    async fn a_profile_being_set_up_is_never_told_until_a_check_found_it_good() {
        let mut w = World::new("setting-up").await;
        let (_home, _) = uber(&mut w).await;
        let new = added(&mut w, "uber", "Work").await;
        w.checked(&new, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        let row = w.row(&new).await;
        assert_eq!((row.auth_state, row.health_incident_epoch, row.health_last_ok_at), (ProfileAuthState::Expired, 0, None), "no incident while set up");
        assert!(w.alert(&new).await.is_none());
        w.checked(&new, Found::Ok).await;
        assert!(w.row(&new).await.health_last_ok_at.is_some());
        w.checked(&new, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        assert!(matches!(w.alert(&new).await, Some(Ok(_))), "found good once: told");
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA` (P2-2): a new profile not checked yet
    /// is its setup sheet's while the sheet may still be at it (within
    /// [`UNCHECKED_GRACE`], or while a live sign-in runs for it); past that,
    /// a background check runs on it, so one that signed in heals to `ok`
    /// and one that never did reads signed out, with no incident (it was
    /// never good) and nothing told.
    #[tokio::test]
    async fn an_unchecked_profile_is_checked_in_the_background_once_past_its_setup_grace() {
        let mut w = World::new("unchecked-grace").await;
        let (_home, _) = uber(&mut w).await;
        let unchecked = |name: &str| {
            Command::IntegrationProfileAdd(IntegrationProfileAdd {
                start_unchecked: true,
                integration_id: "uber".into(),
                name: name.into(),
                slug: None,
                account_label: String::new(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::Standard,
                git: None,
                provider: None,
                fields: Default::default(),
            })
        };
        let works: IntegrationProfileId = w.made(unchecked("Works")).await;
        let never: IntegrationProfileId = w.made(unchecked("Never")).await;
        let connection = w.record.read(|store| Ok(store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == "uber"))).await.unwrap().expect("connected");
        let uber = entry("uber");
        let row = w.row(&works).await;
        assert_eq!(row.auth_state, ProfileAuthState::Unchecked);
        let now = w.record.now();
        assert_eq!(skipped(&row, Some(&connection), now, false), Some("its sign-in is being set up"), "within its grace: the sheet's");
        // Past its grace.
        w.clock.advance(2 * LOCAL_EVERY.as_millis() as Millis);
        let now = w.record.now();
        assert_eq!(skipped(&row, Some(&connection), now, true), Some("its sign-in is being set up"), "a live sign-in runs for it: left to it");
        assert_eq!(skipped(&row, Some(&connection), now, false), None, "past its grace with no sign-in running: checked");
        assert!(due(&uber, &row, now, None), "and due, never tested since it was made");
        // Passing outages say nothing of it: still unchecked and used by
        // nothing, never `unreachable` (usable, read as connected) (Review 2 P2-A).
        for _ in 0..3 {
            w.checked(&works, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: "connection timed out".into() }).await;
        }
        let row = w.row(&works).await;
        assert_eq!(row.auth_state, ProfileAuthState::Unchecked, "outages never make it usable");
        assert!(!row.auth_state.usable());
        // One that signed in heals; one that never did reads signed out,
        // with no incident and nothing to tell.
        w.checked(&works, Found::Ok).await;
        assert_eq!(w.row(&works).await.auth_state, ProfileAuthState::Ok);
        w.checked(&never, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() }).await;
        let row = w.row(&never).await;
        assert_eq!((row.auth_state, row.health_incident_epoch, row.health_last_ok_at), (ProfileAuthState::Expired, 0, None), "never good: no incident");
        assert!(w.alert(&never).await.is_none(), "nothing told");
    }

    /// Wave 4C, Review 2 P2-1: a working profile macOS is back to never
    /// having asked for (a privacy reset, a new identity of Pill Node's)
    /// has lost its permission, one incident told; a new one, or one moved
    /// to another machine, stays not checked, with none, though a check
    /// found it good once.
    #[tokio::test]
    async fn a_working_profile_back_to_not_asked_is_an_incident_and_a_new_or_moved_one_is_none() {
        let mut w = World::new("not-asked-again").await;
        w.member(Command::IntegrationConnect(IntegrationConnect { integration_id: "apple-calendar".into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() })).await;
        let calendar = entry("apple-calendar");
        let said = format!("Pill Node {} access to your calendars yet: check again from its setup, then choose Allow on this Mac's screen", pill_proto::integrations_exec::LOCAL_PERMISSION_NOT_ASKED);
        let not_asked = |background: bool| classify(&calendar, None, &probed(true, false, &said), background);
        let add = |name: &str| {
            Command::IntegrationProfileAdd(IntegrationProfileAdd {
                start_unchecked: true,
                integration_id: "apple-calendar".into(),
                name: name.into(),
                slug: None,
                account_label: String::new(),
                host: None,
                node: None,
                capability_tier: CapabilityTier::Standard,
                git: None,
                provider: None,
                fields: Default::default(),
            })
        };
        for (name, background) in [("Mine", true), ("Hers", false)] {
            let id: IntegrationProfileId = w.made(add(name)).await;
            // New: not checked, however often it is looked at.
            for _ in 0..2 {
                let found = settled(&w.record, &w.row(&id).await, not_asked(background)).await;
                w.checked(&id, found).await;
                let row = w.row(&id).await;
                assert_eq!((row.auth_state, row.health_incident_epoch), (ProfileAuthState::Unchecked, 0), "{name}: new");
            }
            // Working, then not asked again: taken back, once. The row the
            // check began with is older than the pass, and is not believed.
            let before = w.row(&id).await;
            w.checked(&id, Found::Ok).await;
            for _ in 0..2 {
                let found = settled(&w.record, &before, not_asked(background)).await;
                w.checked(&id, found).await;
                let row = w.row(&id).await;
                assert_eq!((row.auth_state, row.health_incident_epoch), (ProfileAuthState::PermissionRevoked, 1), "{name}: worked before");
                assert_eq!(row.auth_reason.as_deref(), Some(said.as_str()), "{name}: the same reason");
            }
            w.checked(&id, Found::Ok).await;
            assert_eq!(w.row(&id).await.auth_state, ProfileAuthState::Ok, "{name}: allowed again");
        }
        // Moved: not checked where it now runs, its last good check kept.
        let id: IntegrationProfileId = w.made(add("Moved")).await;
        let mut moved = w.row(&id).await;
        moved.health_last_ok_at = Some(1);
        assert_eq!(moved.auth_state, ProfileAuthState::Unchecked);
        assert!(matches!(settled(&w.record, &moved, not_asked(true)).await, Found::Broken { state: ProfileAuthState::Unchecked, .. }), "never its last good check");
        // Removed meanwhile: nothing is said of it, as of a metered one.
        w.member(Command::IntegrationProfileRemove(pill_proto::IntegrationProfileRemove { profile: id.clone() })).await;
        let gone = settled(&w.record, &moved, not_asked(true)).await;
        assert_eq!(gone, Found::Unknown(REMOVED_MEANWHILE.into()));
        assert!(gone.command(&id).is_none(), "and nothing is kept");
        // Nothing else is read again.
        for state in [ProfileAuthState::Ok, ProfileAuthState::Unchecked] {
            for found in [Found::Ok, Found::Unknown("away".into()), Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason: "timed out".into() }] {
                assert_eq!(unasked_of(state, found.clone()), found);
            }
        }
    }

    /// A first test's passing failure (an outage, an app closed) leaves a
    /// profile being set up unchecked, never `unreachable` (usable): for
    /// each of [`FIRST_TEST_OUTAGES`], as its own words are read.
    #[tokio::test]
    async fn a_first_tests_outage_leaves_a_profile_being_set_up_unchecked() {
        let mut w = World::new("first-test-outage").await;
        for (id, line) in FIRST_TEST_OUTAGES {
            w.member(Command::IntegrationConnect(IntegrationConnect { integration_id: (*id).into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() })).await;
            let new: IntegrationProfileId = w
                .made(Command::IntegrationProfileAdd(IntegrationProfileAdd {
                    start_unchecked: true,
                    integration_id: (*id).into(),
                    name: "Work".into(),
                    slug: None,
                    account_label: String::new(),
                    host: None,
                    node: None,
                    capability_tier: CapabilityTier::Standard,
                    git: None,
                    provider: None,
                    fields: Default::default(),
                }))
                .await;
            let (state, transient) = classify_reason(&entry(id), None, line, false);
            for _ in 0..2 {
                w.checked(&new, Found::Broken { state, transient, reason: (*line).into() }).await;
            }
            let row = w.row(&new).await;
            assert_eq!(row.auth_state, ProfileAuthState::Unchecked, "{id}: {line}");
            assert!(!row.auth_state.usable(), "{id}");
        }
    }

    /// P2-4: a standing approval said permitted is used first (`rule.used`,
    /// as the owner's assistant thread's): logged, its limits binding; a
    /// use its minimum gap refuses is told as not permitted.
    #[tokio::test]
    async fn a_standing_approval_is_used_before_it_is_said_permitted_and_its_gap_binds() {
        let mut w = World::new("rule-used").await;
        let (home, _) = uber(&mut w).await;
        w.hub(Command::AssistantA2aSend(A2aSend { id: None, to: Some(A2aParty::Owner), on_behalf: None, kind: A2aKind::Request, text: "hello".into(), urgent: false, spend: None })).await;
        let limits = pill_proto::Limits { min_gap: Some(24 * 60 * 60 * 1000), ..Default::default() };
        let rule: RuleId = w
            .made(Command::RuleAdd(RuleAdd {
                id: None,
                scope: pill_proto::Scope::Workspace,
                role: None,
                text: "My assistant may sign Uber in again, once a day.".into(),
                origin: None,
                kind: pill_proto::RuleKind::Standing { standing: pill_proto::Standing { gate: "integration.auto_reauth:uber".into(), limits, per_thing: false, never: Vec::new(), notice_after_use: true } },
                private: false,
                answers: Vec::new(),
                replaces: Vec::new(),
            }))
            .await;
        let ended = || Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: "not logged in".into() };
        w.checked(&home, ended()).await;
        assert!(tell_profile(&w.record, &home, "Uber".into(), Some(AuthFlow::BrowserSession)).await);
        let uses = |w: &World| {
            let rule = rule.clone();
            let record = w.record.clone();
            async move { record.read(move |store| Ok(store.find::<pill_proto::Rule>(rule.as_str())?.map_or(0, |r| r.uses))).await.unwrap() }
        };
        assert_eq!(uses(&w).await, 1, "logged as used");
        let told = w.told().await;
        assert!(told[0].text.contains("\"auto_reauth_permitted\":true") && told[0].text.contains(rule.as_str()), "{}", told[0].text);

        // Inside its gap: refused, so told as not permitted.
        w.checked(&home, Found::Ok).await;
        w.clock.advance(60_000);
        w.checked(&home, ended()).await;
        assert!(tell_profile(&w.record, &home, "Uber".into(), Some(AuthFlow::BrowserSession)).await);
        assert_eq!(uses(&w).await, 1, "the gap held");
        let told = w.told().await;
        assert_eq!(told.len(), 2);
        let last = told.iter().max_by_key(|m| m.at).unwrap();
        assert!(last.text.contains("\"auto_reauth_permitted\":false") && !last.text.contains(rule.as_str()), "{}", last.text);
    }

    /// P1-1, a legacy connection: one kept for a sealed compartment alone
    /// is never told to the owner's assistant; one kept everywhere is.
    #[tokio::test]
    async fn a_connection_kept_for_sealed_work_alone_is_never_told_to_the_owners_assistant() {
        let mut w = World::new("sealed-connection").await;
        let (_home, client) = uber(&mut w).await;
        let make = |name: &str| -> Command {
            serde_json::from_value(json!({ "name": "connection.make", "args": { "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "legacy-tool" } } })).unwrap()
        };
        let sealed: ConnectionId = w.made(make("Client tool")).await;
        let open: ConnectionId = w.made(make("Shared tool")).await;
        let reach = |connection: &ConnectionId, reach: Reach| -> Command {
            serde_json::from_value(json!({ "name": "reach.set", "args": { "target": { "kind": "connection", "connection": connection }, "reach": reach, "force": true } })).unwrap()
        };
        w.member(reach(&sealed, Reach { projects: pill_proto::ProjectReach::Only { projects: vec![client] }, ..Reach::nowhere() })).await;
        w.member(reach(&open, Reach::everywhere())).await;
        for connection in [&sealed, &open] {
            let id = connection.clone();
            let version = w.record.read(move |store| Ok(store.find::<Connection>(id.as_str())?.unwrap().reader.versions.last().map_or(0, |v| v.number))).await.unwrap();
            let state = |state: ConnectionState| Command::HubConnectionChecked(pill_proto::command::ConnectionChecked { connection: connection.clone(), version, state, reason: None });
            w.hub(state(ConnectionState::Ok)).await;
            w.hub(state(ConnectionState::SignIn)).await;
            tell_connection(&w.record, connection).await;
        }
        let told = w.told().await;
        assert_eq!(told.len(), 1, "only the open one");
        assert!(told[0].text.contains("Shared tool") && !told[0].text.contains("Client tool"), "{}", told[0].text);
    }

    /// P1-4's sight: a hosted server's profile named in a thread's
    /// `integration_profile_test` is the profile to open work, and none
    /// (read as one not there) to a thread in a sealed project.
    #[tokio::test]
    async fn a_hosted_servers_profile_is_none_to_a_sealed_threads_test() {
        let mut w = World::new("remote-test-sight").await;
        let (_home, client) = uber(&mut w).await;
        w.member(Command::IntegrationConnect(IntegrationConnect { integration_id: "notion".into(), tier: IntegrationTier::OpenSourceCli, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() })).await;
        let work = added(&mut w, "notion", "Work").await;
        let thread = |project: Option<ProjectId>| -> Command {
            serde_json::from_value(json!({ "name": "thread.create", "args": { "title": "Checks", "project": project } })).unwrap()
        };
        let open: pill_proto::ThreadId = w.made(thread(None)).await;
        let sealed: pill_proto::ThreadId = w.made(thread(Some(client))).await;
        let seen = |by: pill_proto::ThreadId| {
            let record = w.record.clone();
            async move { record.read(move |store| remote_test_row(store, "notion", "work", Some(&by))).await.unwrap().map(|row| row.id) }
        };
        assert_eq!(seen(open).await, Some(work.clone()), "open work sees it");
        assert_eq!(seen(sealed).await, None, "a sealed thread is told one not there");
        let by_member = w.record.read(|store| remote_test_row(store, "notion", "work", None)).await.unwrap();
        assert_eq!(by_member.map(|row| row.id), Some(work));
    }

    /// A profile made before its integration moved to a hosted sign-in
    /// keeps the values its API key asked for. With no sign-in kept, its
    /// check finds it signed out, never nothing to say (which left it
    /// reading as Connected).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_from_before_its_hosted_sign_in_is_found_signed_out() {
        let dir = std::env::temp_dir().join(format!("pill-health-stale-fields-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        // Straight to the record: the hub refuses these values today.
        let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "notion", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "site": "acme.example.com", "email": "sam@example.com", "board": "OPS" } } });
        for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "notion" } })), ("add", add)] {
            hub.record.apply(Envelope::new(id, Actor::Member { member: member.clone() }, serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        let row = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "notion").unwrap();
        assert_eq!((row.fields.len(), row.auth_state), (3, ProfileAuthState::Ok), "the premise");
        for background in [true, false] {
            let found = remote_check(&hub.way, &entry("notion"), &row, background).await;
            assert_eq!(found, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: NOT_SIGNED_IN.into() }, "background: {background}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A value kept that its manifest no longer takes, under a name it still
    /// asks for, reaches no server: found signed out, saying why, in the
    /// background as in the member's own test, never left as it stood. A
    /// server that signs in with nothing has no sign-in to end.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_value_its_manifest_no_longer_takes_is_found_signed_out() {
        let dir = std::env::temp_dir().join(format!("pill-health-gone-option-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        // Straight to the record: the hub refuses this site today.
        let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "datadog", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "site": "ddog-gov.com" } } });
        for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "datadog" } })), ("add", add)] {
            hub.record.apply(Envelope::new(id, Actor::Member { member: member.clone() }, serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        let row = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "datadog").unwrap();
        for background in [true, false] {
            let found = remote_check(&hub.way, &entry("datadog"), &row, background).await;
            assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason } if reason.contains("site is not one of its options")), "background: {background}: {found:?}");
        }
        let mut keyless = entry("datadog");
        keyless.manifest.auth.flow = Some(AuthFlow::None);
        let found = remote_check(&hub.way, &keyless, &row, false).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, .. }), "{found:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A server that signs in with nothing, its profile not checked yet and
    /// its address not to be made of what is kept: not reached, for now, in
    /// the background as in the member's own test, so it stays not checked
    /// however often it is found so (never `unreachable`, which is usable). A
    /// server that signs in is found signed out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_keyless_profile_not_checked_yet_stays_so_while_its_address_cannot_be_made() {
        let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub("health-keyless-address", None).await;
        // Straight to the record: the hub refuses this region today.
        let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "intercom", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "region": "gone" }, "start_unchecked": true } });
        for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "intercom" } })), ("add", add)] {
            hub.record.apply(Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        let row = || async { hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "intercom").unwrap() };
        let signs_in = entry("intercom");
        let mut keyless = signs_in.clone();
        keyless.manifest.auth.flow = Some(AuthFlow::None);
        assert_eq!(row().await.auth_state, ProfileAuthState::Unchecked, "the premise");
        for (n, background) in [true, false, true, false].into_iter().enumerate() {
            let now = row().await;
            let found = remote_check(&hub.way, &keyless, &now, background).await;
            assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("region")), "background: {background}: {found:?}");
            hub.way.record.hub(hub.way.command_id("test-keyless", &n.to_string()), Command::HubIntegrationProfileChecked(found.command(&now.id).unwrap())).await.unwrap();
            let after = row().await;
            assert_eq!((after.auth_state, after.health_consecutive_failures), (ProfileAuthState::Unchecked, n as u32 + 1), "background: {background}");
            assert!(!after.auth_state.usable());

            let found = remote_check(&hub.way, &signs_in, &now, background).await;
            assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Expired, transient: false, .. }), "background: {background}: {found:?}");
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hosted server's key is held to its service's own check by the health
    /// check, background or not: found signed out as it is refused there. A
    /// 2xx, billed, is an incident at once and never asked for again in the
    /// background, until the member's own test passes. A plugin of the
    /// owner's own by that id, or a manifest that does not name the host,
    /// never has its key sent there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hosted_servers_key_is_held_to_its_services_own_check() {
        use crate::remote_mcp_key::{kept_key, refused_words, tests::{as_rentcast, Service}, BILLED};
        const KEY: &str = "rc_0123456789abcdef";
        let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub("health-key-site", None).await;
        let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" } });
        for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "browser-use-cloud" } })), ("add", add)] {
            hub.record.apply(Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        let service = Arc::new(Service { site: Mutex::new(Ok((200, ""))), asked: Default::default() });
        hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(service.clone());
        let row = || async { hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "browser-use-cloud").unwrap() };
        let kept = |found: Found, n: &'static str| {
            let hub = &hub;
            async move { hub.way.record.hub(hub.way.command_id("test-key-site", n), Command::HubIntegrationProfileChecked(found.command(&row().await.id).expect("a finding"))).await.unwrap() }
        };
        let answers = |status: u16, body: &'static str| *service.site.lock().unwrap() = Ok((status, body));
        let asked = || std::mem::take(&mut *service.asked.lock().unwrap()).len();
        let mut rentcast = entry("browser-use-cloud");
        as_rentcast(&mut rentcast);
        let token_key = crate::remote_mcp::token_key("rentcast", Some(row().await.id.as_str()));
        let url = rentcast.remote_mcp_url(None, &Default::default()).unwrap();
        let keep = || crate::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone()).save(&token_key, &kept_key(KEY, &url).unwrap(), 1).unwrap();
        keep();
        const LIVE: (u16, &str) = (400, r#"{"error":"resource/bad-request"}"#);

        for background in [true, false] {
            let now = row().await;
            answers(LIVE.0, LIVE.1);
            assert_eq!(remote_check(&hub.way, &rentcast, &now, background).await, Found::Ok, "background: {background}");
            assert_eq!(asked(), 1, "background: {background}: its service was asked");
            answers(401, r#"{"error":"auth/api-key-invalid"}"#);
            assert_eq!(remote_check(&hub.way, &rentcast, &now, background).await, Found::Broken { state: ProfileAuthState::Expired, transient: false, reason: refused_words("RentCast") }, "background: {background}");
            keep();
            answers(403, r#"{"error":"billing/subscription-inactive"}"#);
            assert!(matches!(remote_check(&hub.way, &rentcast, &now, background).await, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, .. }), "background: {background}");
            *service.site.lock().unwrap() = Err(format!("could not send {KEY}"));
            let away = remote_check(&hub.way, &rentcast, &now, background).await;
            assert!(matches!(&away, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("could not send") && !reason.contains(KEY)), "background: {background}: {away:?}");
            asked();

            answers(LIVE.0, LIVE.1);
            for (built_in, folder) in [(false, None), (true, Some("/home/me/rentcast".to_owned()))] {
                let mut own = rentcast.clone();
                (own.manifest.built_in, own.package_dir) = (built_in, folder);
                assert_eq!(remote_check(&hub.way, &own, &now, background).await, Found::Ok, "built in: {built_in}");
                assert_eq!(asked(), 0, "built in: {built_in}: its key went to RentCast");
            }
            let mut unnamed = rentcast.clone();
            unnamed.manifest.permissions.network.retain(|host| host != "api.rentcast.io");
            assert!(matches!(remote_check(&hub.way, &unnamed, &now, background).await, Found::Unknown(why) if why.contains("permissions.network")));
            assert_eq!(asked(), 0, "a host its manifest does not name");
        }

        // Good, then answered as a billed call: told at once, asked no more.
        kept(Found::Ok, "good").await;
        answers(200, r#"{"price":221000}"#);
        let billed = remote_check(&hub.way, &rentcast, &row().await, true).await;
        assert!(matches!(&billed, Found::Broken { state: ProfileAuthState::Unreachable, transient: false, reason } if reason.contains(BILLED)), "{billed:?}");
        assert_eq!(asked(), 1);
        kept(billed, "billed").await;
        let now = row().await;
        assert_eq!((now.auth_state, now.health_incident_epoch), (ProfileAuthState::Unreachable, 1), "never silently");
        assert!(now.auth_reason.as_deref().is_some_and(|why| why.contains(BILLED)), "{:?}", now.auth_reason);
        for _ in 0..3 {
            assert!(matches!(remote_check(&hub.way, &rentcast, &now, true).await, Found::Unknown(_)));
        }
        assert_eq!(asked(), 0, "a background check spends nothing more");
        // The member's own test asks, and its pass starts the checks again.
        answers(LIVE.0, LIVE.1);
        let passed = remote_check(&hub.way, &rentcast, &now, false).await;
        assert_eq!((&passed, asked()), (&Found::Ok, 1));
        kept(passed, "passed").await;
        assert_eq!((remote_check(&hub.way, &rentcast, &row().await, true).await, asked()), (Found::Ok, 1));

        // One not checked yet stays so (`unreachable` is usable), and is
        // asked no more either.
        let mut unchecked = row().await;
        unchecked.auth_state = ProfileAuthState::Unchecked;
        answers(200, "");
        let billed = remote_check(&hub.way, &rentcast, &unchecked, true).await;
        let Found::Broken { transient: true, reason, .. } = billed else { panic!("{billed:?}") };
        unchecked.last_health_error = Some(reason);
        asked();
        assert!(matches!(remote_check(&hub.way, &rentcast, &unchecked, true).await, Found::Unknown(_)));
        assert_eq!(asked(), 0);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A hosted server that answers as one, and its token endpoint, which
    /// answers `429` while `busy`: how many times it was asked is counted.
    /// The next request once it `hangs` is answered only when `let_go`.
    #[derive(Default)]
    struct BusyTokens {
        busy: AtomicBool,
        hangs: AtomicBool,
        let_go: Notify,
        asked: std::sync::atomic::AtomicUsize,
    }

    const BUSY_TOKENS_AT: &str = "https://auth.example.com/token";

    impl crate::remote_mcp::Transport for BusyTokens {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let answer = |status: u16, body: Value| crate::remote_mcp::HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: body.to_string().into_bytes() };
            if request.url == BUSY_TOKENS_AT {
                self.asked.fetch_add(1, Ordering::SeqCst);
                if self.hangs.swap(false, Ordering::SeqCst) {
                    self.let_go.notified().await;
                }
                return Ok(match self.busy.load(Ordering::SeqCst) {
                    true => answer(429, json!({})),
                    false => answer(200, json!({ "access_token": "at-new", "token_type": "Bearer", "expires_in": 3600 })),
                });
            }
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
                Some("tools/list") => json!({ "tools": [{ "name": "search" }] }),
                _ => return Ok(answer(202, Value::Null)),
            };
            Ok(answer(200, json!({ "jsonrpc": "2.0", "id": message["id"], "result": result })))
        }
    }

    /// A hub with Notion connected, its one profile's token run out, and its
    /// token endpoint busy.
    struct Busy {
        dir: std::path::PathBuf,
        hub: crate::Hub,
        clock: Arc<crate::ManualClock>,
        server: Arc<BusyTokens>,
        id: IntegrationProfileId,
        token_key: String,
    }

    impl Busy {
        async fn new(name: &str) -> Busy {
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub_at(name, None, clock.clone()).await;
            let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "notion", "name": "Work", "slug": "work", "capability_tier": "standard" } });
            for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "notion" } })), ("add", add)] {
                hub.record.apply(Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
            }
            let server = Arc::new(BusyTokens::default());
            server.busy.store(true, Ordering::SeqCst);
            hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(server.clone());
            let id = busy_row(&hub).await.id;
            let token_key = crate::remote_mcp::token_key("notion", Some(id.as_str()));
            let kept: crate::remote_mcp::RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "at-old", "refresh_token": "rt-1", "expires_at_ms": 1, "resource": "https://mcp.notion.com/mcp", "issuer": "https://auth.example.com", "token_endpoint": BUSY_TOKENS_AT, "client_id": "pill" })).unwrap();
            crate::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone()).save(&token_key, &kept, crate::now_ms()).unwrap();
            Busy { dir, hub, clock, server, id, token_key }
        }

        /// One background check of `row`, kept as the schedule keeps it.
        async fn checked(&self, n: &str, row: &IntegrationProfileRow) -> Found {
            let found = remote_check(&self.hub.way, &entry("notion"), row, true).await;
            if let Some(checked) = found.command(&self.id) {
                self.hub.record.hub(format!("found-{n}"), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
            }
            found
        }

        /// Its token endpoint asked by another than a background check (a
        /// turn, a trigger) once its wait is over, busy still: left alone
        /// anew, and nothing of it kept in the record.
        async fn asked_by_a_turn(&self) {
            let before = self.server.asked.load(Ordering::SeqCst);
            let said = remote_check(&self.hub.way, &entry("notion"), &busy_row(&self.hub).await, false).await;
            assert!(matches!(said, Found::Broken { transient: true, .. }), "{said:?}");
            assert_eq!(self.server.asked.load(Ordering::SeqCst), before + 1);
        }

        /// One background check given `within`, kept a moment later as the
        /// schedule keeps it.
        async fn checked_within(&self, n: &str, within: Duration) -> Found {
            let found = remote_check_within(&self.hub.way, &entry("notion"), &busy_row(&self.hub).await, true, within).await;
            self.clock.advance(1);
            if let Some(checked) = found.command(&self.id) {
                self.hub.record.hub(format!("found-{n}"), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
            }
            self.clock.advance(1);
            found
        }

        /// Check `n` stops waiting on a renewal of its own, the token
        /// endpoint's `nth` request, which hangs: a failure, and the renewal
        /// goes on.
        async fn hangs_on(&self, n: &str, nth: usize) {
            self.server.hangs.store(true, Ordering::SeqCst);
            let found = self.checked_within(n, Duration::from_millis(50)).await;
            assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("its renewal goes on")), "{found:?}");
            self.until("the token endpoint was asked", || self.asked() == nth).await;
            assert!(self.renewing(), "its renewal goes on");
        }

        /// The token endpoint answers the request it held, and the renewal
        /// that made it ends.
        async fn lets_go(&self) {
            self.server.let_go.notify_one();
            self.until("its renewal ended", || !self.renewing()).await;
        }

        async fn until(&self, what: &str, done: impl Fn() -> bool) {
            tokio::time::timeout(Duration::from_secs(20), async {
                while !done() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{what}"));
        }

        fn renewing(&self) -> bool {
            self.hub.way.mcp().unwrap().renewing(&self.token_key)
        }

        fn asked(&self) -> usize {
            self.server.asked.load(Ordering::SeqCst)
        }

        /// How its profile stands, and its failures in a row.
        async fn stands(&self) -> (ProfileAuthState, u32) {
            let row = busy_row(&self.hub).await;
            (row.auth_state, row.health_consecutive_failures)
        }

        async fn done(self) {
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    async fn busy_row(hub: &crate::Hub) -> IntegrationProfileRow {
        hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "notion").unwrap()
    }

    /// A token endpoint left alone for a while: a background check meanwhile
    /// asks nothing and says nothing, so one failure is never counted twice
    /// (`unreachable` on the second). The member's own test asks it at once,
    /// and finds it back as soon as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_token_endpoint_left_alone_is_no_second_failure_and_the_members_test_asks_it() {
        let Busy { dir, hub, server, id, .. } = Busy::new("health-token-wait").await;
        let row = || busy_row(&hub);
        let asked = || server.asked.load(Ordering::SeqCst);

        let found = remote_check(&hub.way, &entry("notion"), &row().await, true).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("429")), "{found:?}");
        hub.record.hub("found-1".to_owned(), Command::HubIntegrationProfileChecked(found.command(&id).unwrap())).await.unwrap();
        for _ in 0..3 {
            let found = remote_check(&hub.way, &entry("notion"), &row().await, true).await;
            assert!(matches!(&found, Found::Waiting { reason, .. } if reason.contains("429")), "{found:?}");
            assert!(found.command(&id).is_none(), "nothing to keep");
        }
        let after = row().await;
        assert_eq!((asked(), after.auth_state, after.health_consecutive_failures), (1, ProfileAuthState::Ok, 1));

        // The member's own: asked each time, and good once it is back.
        let args = json!({ "integration_id": "notion", "profile_id": "work" });
        let test = || async { manual_remote_test(&hub.way, &args, None).await.unwrap().expect("a hosted server's") };
        assert!(matches!(test().await, pill_proto::Output::IntegrationTested { ok: false, error: Some(why), .. } if why.contains("429")));
        assert_eq!(asked(), 2);
        server.busy.store(false, Ordering::SeqCst);
        assert!(matches!(test().await, pill_proto::Output::IntegrationTested { ok: true, .. }));
        assert_eq!((asked(), row().await.auth_state), (3, ProfileAuthState::Ok));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An outage turns and triggers keep running into: each failure of
    /// theirs since the last check is counted by the next one, which asks
    /// nothing itself, so the profile is still found `unreachable`; and
    /// counted once, whatever row a check was scheduled with.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_token_endpoint_others_found_away_since_the_last_check_is_a_failure_counted_once() {
        let busy = Busy::new("health-token-wait-anew").await;
        let asked = || busy.server.asked.load(Ordering::SeqCst);
        let stands = || async {
            let row = busy_row(&busy.hub).await;
            (row.auth_state, row.health_consecutive_failures)
        };

        // Never tested: another's failure is no check's to count.
        busy.asked_by_a_turn().await;
        assert!(matches!(busy.checked("0", &busy_row(&busy.hub).await).await, Found::Waiting { .. }));
        // The first failure, a check's own.
        busy.hub.way.mcp().unwrap().ask_sign_in_anew(&busy.token_key);
        assert!(matches!(busy.checked("1", &busy_row(&busy.hub).await).await, Found::Broken { transient: true, .. }));
        assert_eq!((asked(), stands().await), (2, (ProfileAuthState::Ok, 1)));

        // A turn's, since.
        let scheduled_before = busy_row(&busy.hub).await;
        busy.clock.advance(1);
        busy.asked_by_a_turn().await;
        assert_eq!((asked(), stands().await), (3, (ProfileAuthState::Ok, 1)), "nothing kept of a turn's");
        busy.clock.advance(1);
        let found = busy.checked("2", &scheduled_before).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("429")), "{found:?}");
        assert_eq!((asked(), stands().await), (3, (ProfileAuthState::Unreachable, 2)), "the second in a row, nothing asked");

        // The same one again, also by a check scheduled before it was counted.
        for (n, row) in [("3", busy_row(&busy.hub).await), ("4", scheduled_before)] {
            let found = busy.checked(n, &row).await;
            assert!(matches!(&found, Found::Waiting { .. }), "{n}: {found:?}");
        }
        assert_eq!((asked(), stands().await), (3, (ProfileAuthState::Unreachable, 2)));
        busy.hub.stop().await;
        let _ = std::fs::remove_dir_all(&busy.dir);
    }

    /// A token endpoint that hangs past the time a check has: the check
    /// counts it, and the renewal goes on and fails later. That is the same
    /// request, never a second failure to a check made while the endpoint is
    /// then left alone; a turn's own request made since is one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_renewal_that_fails_after_its_check_stopped_waiting_is_counted_once() {
        let busy = Busy::new("health-token-hangs").await;
        let mcp = busy.hub.way.mcp().unwrap();
        let asked = || busy.server.asked.load(Ordering::SeqCst);
        let stands = || async {
            let row = busy_row(&busy.hub).await;
            (row.auth_state, row.health_consecutive_failures)
        };
        let until = async |what: &str, done: &dyn Fn() -> bool| {
            tokio::time::timeout(Duration::from_secs(20), async {
                while !done() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap_or_else(|_| panic!("{what}"));
        };

        // Its check stops waiting, and is counted after the request was made.
        busy.server.hangs.store(true, Ordering::SeqCst);
        let found = remote_check_within(&busy.hub.way, &entry("notion"), &busy_row(&busy.hub).await, true, Duration::from_millis(50)).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("its renewal goes on")), "{found:?}");
        until("the token endpoint was asked", &|| asked() == 1).await;
        busy.clock.advance(1);
        busy.hub.record.hub("found-1".to_owned(), Command::HubIntegrationProfileChecked(found.command(&busy.id).unwrap())).await.unwrap();
        assert_eq!(stands().await, (ProfileAuthState::Ok, 1));
        assert!(mcp.renewing(&busy.token_key), "its renewal goes on");

        // The renewal fails only now: nothing new to the next check.
        busy.clock.advance(1);
        busy.server.let_go.notify_one();
        until("its renewal ended", &|| !mcp.renewing(&busy.token_key)).await;
        busy.clock.advance(1);
        let found = busy.checked("2", &busy_row(&busy.hub).await).await;
        assert!(matches!(&found, Found::Waiting { reason, .. } if reason.contains("429")), "{found:?}");
        assert_eq!((asked(), stands().await), (1, (ProfileAuthState::Ok, 1)), "nothing asked, nothing counted again");

        // A turn's own request, made since: a second failure.
        busy.asked_by_a_turn().await;
        let found = busy.checked("3", &busy_row(&busy.hub).await).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, .. }), "{found:?}");
        assert_eq!((asked(), stands().await), (2, (ProfileAuthState::Unreachable, 2)));
        busy.hub.stop().await;
        let _ = std::fs::remove_dir_all(&busy.dir);
    }

    /// A second background check that joins the renewal the first one counted,
    /// and stops waiting on it too: the same request still, never a second
    /// failure, and held back until it is over at the latest. A renewal
    /// started since is a failure of its own, counted once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_renewal_still_hanging_is_counted_once_however_many_checks_stop_waiting_on_it() {
        let busy = Busy::new("health-token-hangs-on").await;
        busy.hangs_on("1", 1).await;
        assert_eq!(busy.stands().await, (ProfileAuthState::Ok, 1), "never tested before: counted");
        for n in ["2", "3"] {
            let found = busy.checked_within(n, Duration::from_millis(50)).await;
            let Found::Waiting { reason, retry_at } = &found else { panic!("{n}: {found:?}") };
            assert!(reason.contains("its renewal goes on"), "{n}: {reason}");
            let left = retry_at.saturating_duration_since(Instant::now());
            assert!(left > REMOTE_WITHIN && left <= Duration::from_millis(pill_proto::MCP_PROXY_CALL_TIMEOUT_MS), "{n}: until it is over at the latest: {left:?}");
            assert!(busy.renewing(), "{n}: the same one");
            assert_eq!((busy.asked(), busy.stands().await), (1, (ProfileAuthState::Ok, 1)), "{n}: nothing asked, nothing counted again");
        }

        // It fails, and its wait is over: the next one is another request.
        busy.lets_go().await;
        busy.hub.way.mcp().unwrap().ask_sign_in_anew(&busy.token_key);
        busy.hangs_on("4", 2).await;
        assert_eq!(busy.stands().await, (ProfileAuthState::Unreachable, 2), "a second failure");
        let found = busy.checked_within("5", Duration::from_millis(50)).await;
        assert!(matches!(&found, Found::Waiting { .. }), "{found:?}");
        assert_eq!((busy.asked(), busy.stands().await), (2, (ProfileAuthState::Unreachable, 2)), "counted once too");
        busy.lets_go().await;
        busy.done().await;
    }

    /// The same, where the renewal fails while the second check still waits
    /// on it: that is the failure the first one counted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hanging_renewal_that_fails_as_a_second_check_waits_on_it_is_counted_once() {
        let busy = Busy::new("health-token-hangs-joined").await;
        busy.hangs_on("1", 1).await;
        assert_eq!(busy.stands().await, (ProfileAuthState::Ok, 1));
        // Let go only once the check waits on it (`biased`: polled first, it
        // joins the renewal before it first waits on anything).
        let row = busy_row(&busy.hub).await;
        let (way, notion) = (busy.hub.way.clone(), entry("notion"));
        let mut check = std::pin::pin!(remote_check_within(&way, &notion, &row, true, Duration::from_secs(20)));
        tokio::select! {
            biased;
            found = &mut check => panic!("it is still hanging: {found:?}"),
            _ = std::future::ready(()) => {}
        }
        assert!(busy.renewing(), "joined as it hangs");
        busy.server.let_go.notify_one();
        let found = check.await;
        let Found::Waiting { reason, retry_at } = &found else { panic!("{found:?}") };
        assert!(reason.contains("429"), "{reason}");
        assert!(*retry_at <= Instant::now() + Duration::from_secs(15), "until its token endpoint may be asked again");
        assert!(found.command(&busy.id).is_none(), "nothing to keep");
        assert_eq!((busy.asked(), busy.stands().await), (1, (ProfileAuthState::Ok, 1)));
        busy.done().await;
    }

    /// The member's own test that joins a renewal still hanging: asked for,
    /// and not answered, so it fails, whoever counted that renewal before. The
    /// renewal is not cut short by it: what it is given in the end is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_members_test_of_a_renewal_still_hanging_fails_and_leaves_it_to_its_end() {
        let busy = Busy::new("health-token-hangs-member").await;
        busy.hangs_on("1", 1).await;
        let found = remote_check_within(&busy.hub.way, &entry("notion"), &busy_row(&busy.hub).await, false, Duration::from_millis(50)).await;
        assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Unreachable, transient: true, reason } if reason.contains("its renewal goes on")), "{found:?}");
        assert!(found.command(&busy.id).is_some(), "kept as a failure");
        assert!(busy.renewing(), "not cut short");

        busy.server.busy.store(false, Ordering::SeqCst);
        busy.lets_go().await;
        let kept = crate::remote_mcp::RemoteMcpTokenStore::new(busy.hub.keys.clone()).load(&busy.token_key).unwrap().0;
        assert_eq!((kept.access_token.as_str(), busy.asked()), ("at-new", 1));
        assert_eq!(busy.checked("2", &busy_row(&busy.hub).await).await, Found::Ok);
        busy.done().await;
    }

    /// A check that asked nothing waits until just past the time its token
    /// endpoint is left alone, never past its own interval; one that says
    /// nothing for any other reason, its interval.
    #[test]
    fn a_check_that_asked_nothing_is_quiet_until_its_token_endpoint_may_be_asked() {
        let now = Instant::now();
        let waiting = Found::Waiting { reason: "answered 429".into(), retry_at: now + Duration::from_secs(15) };
        assert_eq!(waiting.quiet_until(now, SERVER_EVERY), now + Duration::from_secs(15) + WAIT_RETRY_GRACE);
        assert_eq!(waiting.quiet_until(now, Duration::from_secs(5)), now + Duration::from_secs(5));
        assert_eq!(Found::Unknown("the machine refused it".into()).quiet_until(now, SERVER_EVERY), now + SERVER_EVERY);
    }

    /// The schedule: a check due while its token endpoint is left alone is
    /// held back only until just past the time that may be asked again
    /// ([`WAIT_RETRY_GRACE`]), not a whole interval; it is made by the first
    /// pass ([`TICK`]) after that, once [`RETRY`] is over too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_check_due_while_a_token_endpoint_is_left_alone_is_made_again_once_it_may_be_asked() {
        let busy = Busy::new("health-token-wait-schedule").await;
        let asked = || busy.server.asked.load(Ordering::SeqCst);
        busy.checked("1", &busy_row(&busy.hub).await).await;
        busy.clock.advance(2 * SERVER_EVERY.as_millis() as Millis);
        let health = IntegrationHealth::new(busy.hub.way.clone(), None);
        let ended = async || {
            tokio::time::timeout(Duration::from_secs(20), async {
                while health.seen().going.contains(&busy.id) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("its check ended")
        };

        health.pass(true).await;
        ended().await;
        let left = health.seen().quiet_until.get(&busy.id).copied().expect("quiet").saturating_duration_since(Instant::now());
        assert!(left <= Duration::from_secs(16), "15s and the grace, not {SERVER_EVERY:?}: {left:?}");
        assert_eq!((asked(), busy_row(&busy.hub).await.health_consecutive_failures), (1, 1), "nothing asked, nothing counted");

        // Not before then, whatever else would let it be.
        health.seen().tried.clear();
        health.pass(true).await;
        assert!(!health.seen().tried.contains_key(&busy.id), "still quiet");

        // Its time over, and the endpoint back.
        busy.server.busy.store(false, Ordering::SeqCst);
        busy.hub.way.mcp().unwrap().ask_sign_in_anew(&busy.token_key);
        health.seen().quiet_until.insert(busy.id.clone(), Instant::now());
        health.pass(true).await;
        ended().await;
        let row = busy_row(&busy.hub).await;
        assert_eq!((asked(), row.auth_state, row.health_consecutive_failures), (2, ProfileAuthState::Ok, 0));
        busy.hub.stop().await;
        let _ = std::fs::remove_dir_all(&busy.dir);
    }

    /// The profile a hosted server's test names is found past another
    /// integration's that does not read, the member's and a thread's alike;
    /// one of its own that does not is an error, never none there.
    #[test]
    fn a_hosted_servers_test_finds_its_profile_past_another_integrations() {
        use super::super::tests::Unread;
        let w = Unread::new("remote-test-past", &["linear", "docker"]);
        let found = |named: &str| [None, Some(&w.row.id)].map(|by| remote_test_row(&w.store, "linear", named, by).map(|row| row.map(|row| row.slug)));
        let said = |found: [Result<Option<String>, StoreError>; 2]| found.map(Result::unwrap);
        let work = || [Some("work".to_owned()), Some("work".to_owned())];
        assert_eq!((said(found("work")), said(found("gone"))), (work(), [None, None]), "the premise");
        w.spoiled(Unread::PROFILES, "docker", || assert_eq!((said(found("work")), said(found("gone"))), (work(), [None, None]), "another's"));
        w.spoiled(Unread::PROFILES, "linear", || assert!(found("work").iter().chain(&found("gone")).all(Result::is_err), "its own"));
    }
}
