//! Git accounts and the pull requests tied to items and threads, read from
//! their forges.
//!
//! An account signed in with a CLI on a node is read through that node:
//! the node runs the forge's tool (`ForgeCall`), with the tool's own login.
//! An account signed in through pill.dev is read by the hub from the
//! forge's web API, with the token kept under the account's `secret_ref`.
//! Both are data ([`ForgeCli`], [`pill_proto::wire::ForgeApi`]) and give the
//! same fields, so one reading turns either into the record's
//! `hub.pr_checked`. Nothing here names a forge.
//!
//! An account is checked from what its node last found (its CLI signed in
//! to its host as its login) or, for an app sign-in, by asking the API who
//! the token is (`hub.git_account_checked`). A pull request's failing lines
//! and its review comments become notes on the diff a client shows beside
//! the thread.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_proto::client::DiffNote;
use pill_proto::command::{GitAccountChecked, PrChecked};
use pill_proto::wire::{pick, ChangedFile, ForgeCli, ForgeOrder, FoundFrame};
use pill_proto::{CheckState, GitAccount, GitAccountId, GitAccountState, GitSignIn, LineNote, Millis, NodeId, PrCheck, PrLink, PrLinkId, PrReview, PrState, ReviewVerdict};
use pill_record::redact::FORGE_TOKEN_PREFIXES;
use serde_json::Value;

use crate::decisions::Https;
use crate::files::Files;
use crate::jobs::{check_feature_or_away, FeatureGate};
use crate::keys::Keys;
use crate::setup::Setup;

/// The fields one answer of a call gives.
pub type Item = BTreeMap<String, Value>;

/// How long the forge's API has for one answer.
const API_WAIT: Duration = Duration::from_secs(20);
/// The most of an answer read.
const API_MOST: usize = 8 << 20;

/// What a forge said of one pull request, call by call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub pr: Option<Item>,
    pub checks: Vec<Item>,
    pub comments: Vec<Item>,
    pub reviews: Vec<Item>,
}

/// The calls a pull request is read with, after `pr`.
const AFTER_PR: [&str; 3] = ["checks", "comments", "reviews"];

/// The forge tool or API shape an account uses: its CLI by name, else the
/// shape for its forge.
pub fn forge_of<'a>(clis: &'a [ForgeCli], account: &GitAccount) -> Option<&'a ForgeCli> {
    if let GitSignIn::Cli { program, .. } = &account.sign_in {
        if let Some(by_name) = clis.iter().find(|cli| !program.is_empty() && cli.cli == *program) {
            return Some(by_name);
        }
    }
    clis.iter().find(|cli| cli.forge == account.forge.as_str())
}

/// How a CLI account is, by what its node last found: its tool there,
/// signed in to its host as its login. None for an app sign-in.
pub fn found_account(account: &GitAccount, found: &FoundFrame, node_name: &str) -> Option<GitAccountChecked> {
    let GitSignIn::Cli { program, .. } = &account.sign_in else { return None };
    let checked = |state, reason: Option<String>| Some(GitAccountChecked { git_account: account.id.clone(), state, reason });
    let tool: Vec<_> = found.git.iter().filter(|seen| seen.cli == *program || (program.is_empty() && seen.forge == account.forge.as_str())).collect();
    if !tool.iter().any(|seen| seen.installed) {
        return checked(GitAccountState::Failing, Some(format!("{program} is not on {node_name}")));
    }
    let on_host: Vec<_> = tool.iter().filter(|seen| seen.host.as_deref().is_some_and(|host| host.eq_ignore_ascii_case(&account.host))).collect();
    if on_host.iter().any(|seen| seen.login.as_deref().is_some_and(|login| login.eq_ignore_ascii_case(&account.login))) {
        return checked(GitAccountState::Ok, None);
    }
    if let Some(other) = on_host.iter().find_map(|seen| seen.login.clone()) {
        return checked(GitAccountState::Failing, Some(format!("{program} on {node_name} is signed in to {} as {other}, not {}", account.host, account.login)));
    }
    if let Some(error) = tool.iter().find_map(|seen| seen.error.clone()) {
        return checked(GitAccountState::Failing, Some(format!("{program} on {node_name}: {error}")));
    }
    checked(GitAccountState::Failing, Some(format!("{program} on {node_name} is not signed in to {}", account.host)))
}

/// A Git account as its pull requests are read: once moved to a forge
/// profile, it signs in as that profile's Git settings say (what the
/// member set there, which the Git screen never writes over); else as the
/// Git screen says.
pub fn as_its_profile(account: &GitAccount, profiles: &[pill_proto::IntegrationProfileRow]) -> GitAccount {
    let moved = profiles.iter().find(|p| p.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()) == Some(&account.id));
    let mut out = account.clone();
    if let Some(sign_in) = moved.and_then(|p| p.git_config.as_ref()).and_then(|g| g.sign_in.clone()) {
        out.sign_in = sign_in;
    }
    out
}

/// The longest a CLI on a node is waited on for a token.
pub const TOKEN_WAIT: Duration = Duration::from_secs(15);
/// How much past its own wait a caller whose wait is its shared ask's
/// waits to hear that ask's answer, so the two ending at once still says
/// the ask's last reason.
const TOKEN_TELL_GRACE: Duration = Duration::from_millis(50);
/// The most a reason a CLI gave no token says, in characters.
const NOTE_MOST: usize = 240;

/// How a CLI is asked for a token again when an ask fails for a while (the
/// node slow to answer, the forge or the network down a moment): never
/// past the caller's wait, and never for a refusal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TokenRetry<'a> {
    /// The pause before each ask after the first: one more ask for each.
    pub backoffs: &'a [Duration],
    /// How long an ask runs before another is started beside it (when one
    /// more fits after it), so one that hangs leaves time for the next
    /// while it may still answer.
    pub attempt_most: Duration,
    /// The least time left worth another ask, after its pause.
    pub attempt_least: Duration,
}

const TOKEN_BACKOFFS: [Duration; 2] = [Duration::from_millis(250), Duration::from_millis(750)];

impl TokenRetry<'static> {
    pub(crate) const PROD: TokenRetry<'static> = TokenRetry { backoffs: &TOKEN_BACKOFFS, attempt_most: Duration::from_secs(7), attempt_least: Duration::from_millis(500) };
}

/// What one ask for a token came to.
#[derive(Debug)]
pub(crate) enum TokenStep {
    /// Done: the token, or a reason no ask again would change.
    Done(Result<String, String>),
    /// Failed for a while: worth another ask, if there is time. The reason
    /// is said if there is none.
    Again(String),
}

/// When asks for a token stop: the latest any caller sharing them waits
/// until. It only ever moves later, and each move wakes [`ask_until`] so
/// a hedge the longer wait now fits starts on time, as does the ask owed
/// after the newest failed with too little left for its pause.
pub(crate) struct Until {
    at: std::sync::Mutex<tokio::time::Instant>,
    moved: tokio::sync::Notify,
}

impl Until {
    pub(crate) fn new(at: tokio::time::Instant) -> Until {
        Until { at: std::sync::Mutex::new(at), moved: tokio::sync::Notify::new() }
    }

    pub(crate) fn get(&self) -> tokio::time::Instant {
        *self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Moves it to `at` when that is later, waking the asks.
    pub(crate) fn raise(&self, at: tokio::time::Instant) {
        let mut until = self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if at > *until {
            *until = at;
            drop(until);
            self.moved.notify_one();
        }
    }
}

/// Asks with `ask` until one ask is done, it failed for a while too often,
/// or `until` passes (read again at each step, and woken when it moves
/// later). An ask still running after [`TokenRetry::attempt_most`] is
/// kept running while another starts beside it (hedged), but only when one
/// more fits after it: the cap, its pause and [`TokenRetry::attempt_least`]
/// within what is left since it started; else it has all that is left.
/// Whichever ask is done first is taken. The newest ask failing for a
/// while is asked again after its pause, even beside older ones still
/// running (each already past the cap); if that pause does not fit yet,
/// it is owed, and taken the moment a longer wait makes room for it. An
/// older one failing is waited past while the newest still runs. No ask
/// starts past `until`, nor after its pause with less than
/// [`TokenRetry::attempt_least`] left, and at most
/// `1 + retry.backoffs.len()` ever start. `judge` is told what each
/// ask came to (`None`: nothing answered in time); when time runs out, the
/// last reason an ask gave is said, else that none answered.
async fn ask_until<T, F, Fut>(retry: TokenRetry<'_>, until: &Until, mut ask: F, mut judge: impl FnMut(Option<T>) -> TokenStep) -> Result<String, String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    use futures_util::stream::{FuturesUnordered, StreamExt};
    use std::iter::Peekable;
    use tokio::time::Instant;

    /// The end of the next pause, taken when it and an ask after it fit in
    /// what is left.
    fn pause_from(pauses: &mut Peekable<impl Iterator<Item = Duration>>, least: Duration, now: Instant, until: Instant) -> Option<Instant> {
        let left = until.saturating_duration_since(now);
        let pause = *pauses.peek()?;
        (left > pause.saturating_add(least)).then(|| {
            pauses.next();
            now + pause
        })
    }

    let mut pauses = retry.backoffs.iter().copied().peekable();
    // Each ask with its number, so the newest is told from older ones.
    let mut launch = |number: usize| {
        let asking = ask();
        async move { (number, asking.await) }
    };
    let mut flying = FuturesUnordered::new();
    let mut newest = 0;
    flying.push(launch(newest));
    // When the newest ask started, whether it was hedged (or is done) yet,
    // and when the pause before the next ends, while one is under way.
    let (mut started, mut hedged, mut pausing) = (Instant::now(), false, None::<Instant>);
    // The newest failed beside older asks with no room for its pause: the
    // next is owed once a longer wait makes room.
    let mut owed = false;
    let mut last_why: Option<String> = None;
    loop {
        let deadline = until.get();
        if owed && pausing.is_none() {
            if let Some(end) = pause_from(&mut pauses, retry.attempt_least, Instant::now(), deadline) {
                (pausing, owed) = (Some(end), false);
            }
        }
        let hedge_at = match pauses.peek() {
            Some(&pause) if !hedged && pausing.is_none() && !flying.is_empty() => {
                let left = deadline.saturating_duration_since(started);
                (left > retry.attempt_most.saturating_add(pause).saturating_add(retry.attempt_least)).then(|| started + retry.attempt_most)
            }
            _ => None,
        };
        let wake = pausing.or(hedge_at).map_or(deadline, |at| at.min(deadline));
        tokio::select! {
            biased;
            Some((number, answer)) = flying.next(), if !flying.is_empty() => match judge(Some(answer)) {
                TokenStep::Done(done) => return done,
                TokenStep::Again(why) => {
                    // The newest failing fast leaves only asks past the cap
                    // (if any): the next is not held back to its hedge.
                    let was_newest = number == newest;
                    hedged |= was_newest;
                    if pausing.is_none() && (was_newest || flying.is_empty()) {
                        match pause_from(&mut pauses, retry.attempt_least, Instant::now(), until.get()) {
                            Some(end) => (pausing, owed) = (Some(end), false),
                            None if flying.is_empty() => return Err(why),
                            // The newest failed beside older asks still
                            // running: its pause is owed, if any is left.
                            None => owed = pauses.peek().is_some(),
                        }
                    }
                    last_why = Some(why);
                }
            },
            // A caller joined with a longer wait: a hedge, or the ask owed,
            // may fit now (taken at the top of the loop).
            () = until.moved.notified() => {}
            () = tokio::time::sleep_until(wake) => {
                let now = Instant::now();
                let deadline = until.get();
                let left = deadline.saturating_duration_since(now);
                if pausing.is_some_and(|end| now >= end) && !left.is_zero() {
                    pausing = None;
                    if left >= retry.attempt_least {
                        newest += 1;
                        flying.push(launch(newest));
                        (started, hedged) = (now, false);
                    } else if flying.is_empty() {
                        return unanswered(last_why, &mut judge);
                    }
                } else if left.is_zero() {
                    return unanswered(last_why, &mut judge);
                } else if hedge_at.is_some_and(|at| now >= at) {
                    hedged = true;
                    pausing = pause_from(&mut pauses, retry.attempt_least, now, deadline);
                }
            }
        }
    }
}

/// What asks for a token came to when time ran out: the last reason one
/// gave, else what `judge` says of none answering.
fn unanswered<T>(last_why: Option<String>, judge: &mut impl FnMut(Option<T>) -> TokenStep) -> Result<String, String> {
    match last_why {
        Some(why) => Err(why),
        None => match judge(None) {
            TokenStep::Done(done) => done,
            TokenStep::Again(why) => Err(why),
        },
    }
}

/// Whether what a CLI wrote, failing, is the forge or the network failing
/// for a while (as [`crate::sandbox_git::is_transient_git_error`] reads
/// Git, plus what `gh` and Go's HTTP client say): worth another ask. A
/// refusal (401, 403, bad or invalid credentials or token, an "invalid
/// oauth/access/refresh token" and the like, not signed in, a flag the
/// tool does not know) never is, whatever transient words come with it;
/// other words that merely say "invalid" (a broken answer from the
/// network, "invalid response from token endpoint") do not make one. Nor
/// does a 403 alone where the forge says it is its rate limit
/// ([`crate::sandbox_git::is_rate_limit_error`]).
pub(crate) fn is_transient_cli_error(said: &str) -> bool {
    let words: Vec<&str> = said.split_whitespace().filter(|word| !word.contains("://")).collect();
    let lower = format!(" {} ", words.join(" ").to_ascii_lowercase());
    const PERMANENT: &[&str] = &[
        "http 401",
        "http 403",
        "http 404",
        " 401 ",
        " 403 ",
        "bad credentials",
        "invalid token",
        "invalid credentials",
        "invalid_grant",
        "invalid_token",
        "token is invalid",
        "invalid authentication",
        "unauthorized",
        "forbidden",
        "not logged in",
        "not signed in",
        "authentication required",
        "unknown flag",
        "usage:",
        "certificate signed by unknown authority",
        "x509:",
    ];
    // `gh` names where a refused token came from: "The token in GH_TOKEN
    // (or keyring, default) is invalid."
    let token_refused = lower.contains("token") && lower.contains(" is invalid");
    // "invalid oauth token", "invalid or expired access token": "invalid",
    // then only words naming what kind of token, then "token". Any other
    // word between ("invalid response from token endpoint", "invalid JSON
    // in token response", "invalid number of tokens") is no refusal.
    const QUALIFIERS: &[&str] = &[
        "oauth", "oauth2", "access", "refresh", "personal", "api", "bearer", "auth", "or", "and", "expired", "revoked", "cli", "github", "gitlab", "forge", "gh", "glab",
    ];
    let plain: Vec<&str> = lower.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')).collect();
    let invalid_token = plain.iter().enumerate().any(|(at, word)| {
        *word == "invalid" && plain[at + 1..].iter().find(|next| !QUALIFIERS.contains(next)).is_some_and(|next| matches!(*next, "token" | "tokens"))
    });
    let rate_limited = crate::sandbox_git::is_rate_limit_error(&lower);
    let refused = PERMANENT.iter().any(|p| lower.contains(p) && !(rate_limited && matches!(*p, "http 403" | " 403 ")));
    if token_refused || invalid_token || refused {
        return false;
    }
    const TRANSIENT: &[&str] = &[
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "http 429",
        "no such host",
        "i/o timeout",
        "tls handshake timeout",
        "context deadline exceeded",
        "timeout awaiting response headers",
        "http2: server sent goaway",
        "http 408",
        " 408 ",
        "request canceled",
        "connection reset",
        "broken pipe",
        "network is unreachable",
        "temporary failure in name resolution",
        "server misbehaving",
        "error connecting to",
        "check your internet connection",
        "unexpected eof",
        " eof ",
        ": eof",
    ];
    TRANSIENT.iter().any(|t| lower.contains(t)) || crate::sandbox_git::is_transient_git_error(said)
}

/// Whether a CLI's answer that gave no token failed for a while: the tool
/// wrote a transient failure and read nothing, or its own account on the
/// host is failing only for a while (`timeout`, or an `error` that is
/// transient). Not signed in, another login, or a refusal never is.
fn cli_answer_is_transient(account: &GitAccount, said: &pill_proto::wire::ForgeFrame) -> bool {
    let read_nothing = said.items.iter().all(|item| item.values().all(Value::is_null));
    if read_nothing {
        return said.error.as_deref().is_some_and(is_transient_cli_error);
    }
    let (host, login) = (account.host.trim(), account.login.trim());
    let mut failing = said
        .items
        .iter()
        .filter_map(|item| item.get("hosts"))
        .filter_map(Value::as_object)
        .flat_map(|hosts| hosts.iter().filter(|(name, _)| name.trim().eq_ignore_ascii_case(host)).map(|(_, accounts)| accounts))
        .flat_map(|accounts| match accounts {
            Value::Array(list) => list.iter().collect::<Vec<_>>(),
            other => vec![other],
        })
        .filter(|entry| login.is_empty() || entry.get("login").and_then(Value::as_str).is_some_and(|said| said.trim().eq_ignore_ascii_case(login)))
        .filter_map(|entry| {
            let state = entry.get("state").and_then(Value::as_str).map(|state| state.trim().to_ascii_lowercase())?;
            (state != "success").then(|| (state, entry.get("error").and_then(Value::as_str).unwrap_or_default().to_owned()))
        })
        .peekable();
    failing.peek().is_some() && failing.all(|(state, error)| state == "timeout" || (state == "error" && is_transient_cli_error(&error)))
}

/// A token as a tool gave it: trimmed, non-empty, and with no line break,
/// NUL or other control character in it.
fn token_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => {
            let text = text.trim();
            (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_owned())
        }
        _ => None,
    }
}

/// Every `token` string anywhere in what a tool answered, even in an
/// account it did not sign in, so none is ever said back.
fn tokens_in(items: &[Item]) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match value {
                        Value::String(text) if key.eq_ignore_ascii_case("token") && !text.trim().is_empty() => out.push(text.trim().to_owned()),
                        other => walk(other, out),
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|value| walk(value, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for item in items {
        for (key, value) in item {
            match value {
                Value::String(text) if key.eq_ignore_ascii_case("token") && !text.trim().is_empty() => out.push(text.trim().to_owned()),
                other => walk(other, &mut out),
            }
        }
    }
    out
}

/// A reason with every token it might hold hidden, and kept short.
fn hidden(why: &str, tokens: &[String]) -> String {
    let secrets: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let said = scrub_forge_tokens(&crate::sandbox_git::redact_secret(why, &secrets));
    let mut short: String = said.chars().take(NOTE_MOST).collect();
    if short.len() < said.len() {
        short.push('…');
    }
    short
}

/// The fewest token characters after a prefix taken as a token.
const TOKEN_LEAST: usize = 8;

/// `text` with every bare forge token in it said as `[redacted]`: one of
/// [`FORGE_TOKEN_PREFIXES`] (as cased there) at the start of `text` or after any
/// character but an ASCII letter or digit (so after `_`, `-`, `=` or a
/// space, never inside `xgho_…`), then at least [`TOKEN_LEAST`] of
/// `A-Za-z0-9_-`, all of that run hidden with its prefix. A token a tool
/// wrote that was not among those it answered with is never said back
/// either.
pub(crate) fn scrub_forge_tokens(text: &str) -> String {
    let is_token_char = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let (mut at, mut kept) = (0, 0);
    while at < bytes.len() {
        let boundary = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
        let prefix = if boundary { FORGE_TOKEN_PREFIXES.iter().find(|prefix| bytes[at..].starts_with(prefix.as_bytes())) } else { None };
        if let Some(prefix) = prefix {
            let from = at + prefix.len();
            let run = bytes[from..].iter().take_while(|b| is_token_char(**b)).count();
            if run >= TOKEN_LEAST {
                out.push_str(&text[kept..at]);
                out.push_str("[redacted]");
                at = from + run;
                kept = at;
                continue;
            }
        }
        at += 1;
    }
    out.push_str(&text[kept..]);
    out
}

/// Why a CLI's answer gave no token: what [`extract_cli_token`] said, or,
/// where the tool answered nothing, what it wrote instead. A tool that
/// refused its own `token` call's flags (`gh` before 2.81 has no `auth
/// status --json`) is said to be too old; anything else it wrote that
/// mentions a token is never said back, as it may be its own answer.
fn no_token_reason(cli: &str, node_name: &str, host: &str, why: String, said: &pill_proto::wire::ForgeFrame) -> String {
    let Some(error) = said.error.as_deref().map(str::trim).filter(|error| !error.is_empty()) else { return why };
    if !said.items.iter().all(|item| item.values().all(Value::is_null)) {
        return why;
    }
    let lower = error.to_ascii_lowercase();
    // The node keeps the last lines alone: the refusal itself, or only
    // the usage it was followed by.
    let refused = lower.contains("unknown flag") || lower.contains("usage:");
    if refused && (lower.contains("--json") || lower.contains("--show-token")) {
        return format!("{cli} on {node_name} is too old to hand over its sign-in (needs gh 2.81+); update {cli} or switch this Git account to an app/token sign-in");
    }
    let error = if lower.contains("token") { "its answer is not shown, as it may hold a token" } else { error };
    hidden(&format!("{cli} on {node_name} could not give a token for {host}: {error}"), &tokens_in(&said.items))
}

/// The token a CLI account's tool gave for its host and login, from what
/// its `token` call answered: a `token` of its own (and the `login` it is
/// for, when it says), or the `hosts` its tool is signed in to, each a list
/// of accounts with their `login`, `state`, `active` and `token`. The
/// account signed in and active is taken first. Any reason it gives none
/// names no token.
pub(crate) fn extract_cli_token(account: &GitAccount, node_name: &str, program: &str, items: &[Item]) -> Result<String, String> {
    pick_cli_token(account, node_name, program, items).map_err(|why| hidden(&why, &tokens_in(items)))
}

fn pick_cli_token(account: &GitAccount, node_name: &str, program: &str, items: &[Item]) -> Result<String, String> {
    let host = account.host.trim();
    let login = account.login.trim();
    let as_login = if login.is_empty() { String::new() } else { format!(" as {login}") };
    let is_mine = |said: Option<&str>| login.is_empty() || said.is_some_and(|said| said.trim().eq_ignore_ascii_case(login));
    fn login_of(value: &Value) -> Option<String> {
        value.get("login").and_then(Value::as_str).map(str::trim).filter(|said| !said.is_empty()).map(str::to_owned)
    }

    // A token of its own.
    for item in items {
        let Some(given) = item.get("token").filter(|value| !value.is_null()) else { continue };
        if let Some(other) = text(item.get("login")).filter(|said| !is_mine(Some(said))) {
            return Err(format!("{program} on {node_name} is signed in to {host} as {other}, not {login}"));
        }
        return token_text(Some(given)).ok_or_else(|| format!("{program} on {node_name} gave no usable token for {host}{as_login}"));
    }

    // The hosts it is signed in to.
    let mut entries: Vec<&Value> = Vec::new();
    for hosts in items.iter().filter_map(|item| item.get("hosts")).filter_map(Value::as_object) {
        for (_, accounts) in hosts.iter().filter(|(name, _)| name.trim().eq_ignore_ascii_case(host)) {
            match accounts {
                Value::Array(list) => entries.extend(list.iter().filter(|entry| entry.is_object())),
                Value::Object(_) => entries.push(accounts),
                _ => {}
            }
        }
    }
    if entries.is_empty() {
        return Err(format!("{program} on {node_name} is not signed in to {host}"));
    }
    let mine: Vec<&Value> = entries.iter().copied().filter(|entry| is_mine(login_of(entry).as_deref())).collect();
    if mine.is_empty() {
        let other = entries.iter().copied().find_map(login_of).unwrap_or_else(|| "another account".into());
        return Err(format!("{program} on {node_name} is signed in to {host} as {other}, not {login}"));
    }
    fn state_of(entry: &Value) -> Option<String> {
        entry.get("state").and_then(Value::as_str).map(|state| state.trim().to_ascii_lowercase())
    }
    fn succeeded(entry: &Value) -> bool {
        state_of(entry).is_none_or(|state| state == "success")
    }
    fn active(entry: &Value) -> bool {
        entry.get("active").and_then(Value::as_bool).unwrap_or(false)
    }
    if let Some(token) = mine.iter().copied().filter(|entry| succeeded(entry) && active(entry)).find_map(|entry| token_text(entry.get("token"))) {
        return Ok(token);
    }
    if let Some(token) = mine.iter().copied().filter(|entry| succeeded(entry)).find_map(|entry| token_text(entry.get("token"))) {
        return Ok(token);
    }
    if let Some(failing) = mine.iter().copied().find(|entry| !succeeded(entry)) {
        let state = state_of(failing).unwrap_or_default();
        let error = failing.get("error").and_then(Value::as_str).map(str::trim).filter(|error| !error.is_empty()).map(|error| format!(": {error}")).unwrap_or_default();
        return Err(format!("{program} on {node_name} cannot sign in to {host}{as_login} ({state}){error}; sign in again there or switch this Git account to an app/token sign-in"));
    }
    Err(format!("{program} on {node_name} gave no usable token for {host}{as_login}"))
}

/// What one ask of a CLI account's tool for its token came to (`None`: no
/// answer in time): the token, a refusal said at once (not signed in,
/// another login, too old, a bad token), or a failure for a while (its node
/// away, as one reconnecting is, or slow, the forge or the network down a
/// moment) worth another ask. No reason names a token.
fn judge_cli_answer(account: &GitAccount, node_name: &str, cli: &str, answer: Option<Result<pill_proto::wire::ForgeFrame, String>>) -> TokenStep {
    let host = account.host.trim();
    let slow = || format!("{cli} on {node_name} timed out while retrieving a token");
    match answer {
        None => TokenStep::Again(slow()),
        // Said at once each time, so one that stays away costs the pauses alone.
        Some(Err(why)) if why == crate::files::MACHINE_WENT_AWAY => TokenStep::Again(format!("{cli} on {node_name} is offline; connect {node_name} or switch this Git account to an app/token sign-in")),
        Some(Err(why)) if why == crate::files::MACHINE_DID_NOT_ANSWER => TokenStep::Again(slow()),
        Some(Err(why)) => {
            let said = hidden(&format!("{cli} on {node_name} could not give a token for {host}: {why}"), &[]);
            if is_transient_cli_error(&why) {
                TokenStep::Again(said)
            } else {
                TokenStep::Done(Err(said))
            }
        }
        Some(Ok(said)) => match extract_cli_token(account, node_name, cli, &said.items) {
            Ok(token) => TokenStep::Done(Ok(token)),
            Err(why) => {
                let why = no_token_reason(cli, node_name, host, why, &said);
                if cli_answer_is_transient(account, &said) {
                    TokenStep::Again(why)
                } else {
                    TokenStep::Done(Err(why))
                }
            }
        },
    }
}

fn word(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_ascii_lowercase().replace([' ', '-'], "_")),
        _ => None,
    }
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn yes(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(yes)) => *yes,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn number(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::Number(number) => number.as_u64().and_then(|n| u32::try_from(n).ok()),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Where a pull request stands, from its `state`, `merged` and `draft`.
pub fn pr_state(item: &Item) -> PrState {
    if yes(item.get("merged")) {
        return PrState::Merged;
    }
    match word(item.get("state")).as_deref() {
        Some("merged") => PrState::Merged,
        Some("closed" | "locked") => PrState::Closed,
        _ if yes(item.get("draft")) => PrState::Draft,
        _ => PrState::Open,
    }
}

/// Whether a pull request's head branch is in another repository than the
/// one it merges into (a fork's), from its `fork` (said outright), else its
/// `head_repo` and `base_repo` (each a repository's id or `owner/name`): a
/// head repository the forge no longer has (a deleted fork) is another. None
/// when the forge's shape says neither.
pub fn pr_fork(item: &Item) -> Option<bool> {
    match item.get("fork") {
        Some(Value::Bool(fork)) => return Some(*fork),
        Some(Value::String(said)) if said.eq_ignore_ascii_case("true") || said.eq_ignore_ascii_case("false") => return Some(said.eq_ignore_ascii_case("true")),
        _ => {}
    }
    if !item.contains_key("head_repo") {
        return None;
    }
    match (text(item.get("head_repo")), text(item.get("base_repo"))) {
        (Some(head), Some(base)) => Some(!head.eq_ignore_ascii_case(&base)),
        (None, Some(_)) => Some(true),
        _ => None,
    }
}

/// Where a check stands, from its `state`, else its `status`.
pub fn check_state(item: &Item) -> CheckState {
    let said = word(item.get("state")).or_else(|| word(item.get("status")));
    match said.as_deref() {
        Some("success" | "successful" | "passed" | "pass" | "ok") => CheckState::Passed,
        Some("failure" | "failed" | "fail" | "error" | "errored" | "timed_out" | "action_required" | "startup_failure") => CheckState::Failed,
        Some("in_progress" | "running") => CheckState::Running,
        Some("skipped" | "skipping" | "neutral" | "stale") => CheckState::Skipped,
        Some("cancelled" | "canceled" | "cancel") => CheckState::Cancelled,
        _ => CheckState::Queued,
    }
}

/// What a reviewer said, from a review's `verdict`.
pub fn verdict(item: &Item) -> Option<ReviewVerdict> {
    match word(item.get("verdict")).as_deref() {
        Some("approved" | "approve") => Some(ReviewVerdict::Approved),
        Some("changes_requested" | "request_changes") => Some(ReviewVerdict::ChangesRequested),
        Some("commented" | "comment") => Some(ReviewVerdict::Commented),
        _ => None,
    }
}

/// A check's failing lines, where its shape reads them into `lines`: each
/// with its `path`, its `line` (or `start_line`), `end_line` and `text`
/// (or `message`).
fn lines_of(item: &Item) -> Vec<LineNote> {
    let Some(Value::Array(lines)) = item.get("lines") else { return Vec::new() };
    lines
        .iter()
        .filter_map(|line| {
            let path = text(line.get("path"))?;
            let first = number(line.get("line")).or_else(|| number(line.get("start_line"))).filter(|n| *n > 0)?;
            let end_line = number(line.get("end_line")).filter(|end| *end > first);
            let text = text(line.get("text")).or_else(|| text(line.get("message"))).unwrap_or_default();
            Some(LineNote { path, line: first, end_line, text })
        })
        .collect()
}

/// The record's `hub.pr_checked` for what a forge said. None when it did
/// not say what the pull request is.
pub fn checked(link: &PrLinkId, read: &Read) -> Option<PrChecked> {
    let pr = read.pr.as_ref()?;
    let mut checks: Vec<PrCheck> = Vec::new();
    for item in &read.checks {
        let Some(name) = text(item.get("name")) else { continue };
        // A forge lists a check again for each run: its newest is first.
        if checks.iter().any(|check| check.name == name) {
            continue;
        }
        checks.push(PrCheck { name, state: check_state(item), url: text(item.get("link")), lines: lines_of(item) });
    }
    let mut reviews = Vec::new();
    for item in &read.reviews {
        let Some(by) = text(item.get("author")) else { continue };
        let verdict = verdict(item);
        let said = text(item.get("body")).unwrap_or_default();
        if verdict.is_none() && said.is_empty() {
            continue;
        }
        reviews.push(PrReview { by, verdict, text: said, on: None, at: text(item.get("at")).and_then(|at| millis(&at)) });
    }
    for item in &read.comments {
        if yes(item.get("system")) {
            continue;
        }
        let (Some(by), Some(said)) = (text(item.get("author")), text(item.get("body"))) else { continue };
        let on = match (text(item.get("path")), number(item.get("line")).filter(|n| *n > 0)) {
            (Some(path), Some(line)) => {
                let start = number(item.get("start")).filter(|start| *start > 0 && *start < line);
                Some(LineNote { path, line: start.unwrap_or(line), end_line: start.map(|_| line), text: said.clone() })
            }
            _ => None,
        };
        reviews.push(PrReview { by, verdict: None, text: said, on, at: text(item.get("at")).and_then(|at| millis(&at)) });
    }
    Some(PrChecked {
        pr_link: link.clone(),
        state: pr_state(pr),
        title: text(pr.get("title")),
        url: text(pr.get("url")),
        branch: text(pr.get("head")),
        fork: pr_fork(pr),
        checks,
        reviews,
    })
}

/// Whether the record already has the pull request as the forge says it.
pub fn same(row: &PrLink, checked: &PrChecked) -> bool {
    row.checked_at.is_some()
        && row.state == checked.state
        && checked.title.as_ref().is_none_or(|title| *title == row.title)
        && checked.url.as_ref().is_none_or(|url| *url == row.url)
        && (checked.branch.is_none() || checked.branch == row.branch)
        && (checked.fork.is_none() || checked.fork == row.fork)
        && row.checks == checked.checks
        && row.reviews == checked.reviews
}

/// The notes a diff view pins to the changed files' lines: each failing
/// check's lines and each review comment on a line.
pub fn notes(links: &[PrLink], files: &[ChangedFile]) -> Vec<DiffNote> {
    let changed = |path: &str| files.iter().any(|file| file.path == path);
    let mut notes = Vec::new();
    for link in links {
        for check in link.checks.iter().filter(|check| check.state == CheckState::Failed) {
            for line in check.lines.iter().filter(|line| changed(&line.path)) {
                notes.push(DiffNote {
                    path: line.path.clone(),
                    line: line.line,
                    end_line: line.end_line,
                    kind: "check".into(),
                    text: line.text.clone(),
                    by: Some(check.name.clone()),
                    link: check.url.clone(),
                });
            }
        }
        for review in &link.reviews {
            let Some(on) = review.on.as_ref().filter(|on| changed(&on.path)) else { continue };
            notes.push(DiffNote {
                path: on.path.clone(),
                line: on.line,
                end_line: on.end_line,
                kind: "review".into(),
                text: review.text.clone(),
                by: Some(review.by.clone()),
                link: (!link.url.is_empty()).then(|| link.url.clone()),
            });
        }
    }
    notes.sort_by(|a, b| (&a.path, a.line, &a.kind).cmp(&(&b.path, b.line, &b.kind)));
    notes
}

/// `2024-05-01T12:30:00Z`, with a fraction or an offset, in milliseconds
/// since 1970.
pub fn millis(at: &str) -> Option<Millis> {
    let at = at.trim();
    let (date, rest) = at.split_once(['T', ' '])?;
    let mut ymd = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let split = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(split);
    let mut hms = clock.split(':');
    let hour: i64 = hms.next()?.parse().ok()?;
    let minute: i64 = hms.next()?.parse().ok()?;
    let seconds: f64 = hms.next().unwrap_or("0").parse().ok()?;
    let offset = match zone.chars().next() {
        None | Some('Z' | 'z') => 0,
        Some(sign) => {
            let digits: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
            let (h, m) = digits.split_at(digits.len().min(2));
            let minutes = h.parse::<i64>().ok()? * 60 + m.parse::<i64>().unwrap_or(0);
            if sign == '-' {
                -minutes
            } else {
                minutes
            }
        }
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hour * 3_600 + minute * 60 - offset * 60;
    Some(secs * 1_000 + (seconds * 1_000.0).round() as i64)
}

/// What one shared token ask needs, its own to outlive any one caller.
struct CliTokenAsk {
    files: Arc<Files>,
    node: NodeId,
    order: ForgeOrder,
    account: GitAccount,
    node_name: String,
    cli: String,
    backoffs: Vec<Duration>,
    attempt_most: Duration,
    attempt_least: Duration,
    shared: Arc<TokenShared>,
}

/// What one shared token ask and the callers joining it both read.
struct TokenShared {
    /// The latest any of its callers waits until: it runs no longer.
    until: Until,
    /// How many asks of its CLI it may start, and how long one runs before
    /// it counts as hung.
    asks_most: usize,
    attempt_most: Duration,
    /// Its asks so far.
    asked: std::sync::Mutex<Asked>,
}

/// How many asks of its CLI a shared token ask started, when the newest
/// did, and whether that one is still running.
#[derive(Clone, Copy)]
struct Asked {
    count: usize,
    newest: tokio::time::Instant,
    newest_running: bool,
}

impl TokenShared {
    /// Whether a caller arriving at `now` is better served joining it than
    /// asking afresh: it may still start an ask, or its newest is still
    /// running and younger than the cap. One that is done asking with its
    /// newest ask hung (the node reconnected, say) or failed, so only asks
    /// past the cap are left, is left to those already waiting on it.
    fn worth_joining(&self, now: tokio::time::Instant) -> bool {
        let asked = *self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        asked.count < self.asks_most || (asked.newest_running && now.saturating_duration_since(asked.newest) < self.attempt_most)
    }
}

/// Reads pull requests and checks accounts.
pub struct Forges {
    files: Arc<Files>,
    setup: Arc<Setup>,
    keys: Arc<Keys>,
    clis: Vec<ForgeCli>,
    trusted: Vec<PathBuf>,
    client: tokio::sync::OnceCell<Result<Https, String>>,
    /// The token asks under way, one per account on its node.
    token_asks: Arc<std::sync::Mutex<TokenAsks>>,
}

/// The token asks under way, by number, and the newest for each node and
/// account: callers asking for the same account's token at once share one
/// ask of its CLI, so a node is not asked by several at once (each would
/// run the tool, and its keychain and forge, again), unless that ask is
/// stale (see [`TokenShared::worth_joining`]) and a fresh one replaces it
/// as the newest. Only an ask under way is kept: its entry goes the moment
/// it is done, before anyone is told, or once no one waits on it, so a
/// token is never kept past the ask that gave it.
#[derive(Default)]
struct TokenAsks {
    /// The next entry's number, so one that ended is never taken for one
    /// begun after it.
    next: u64,
    under_way: std::collections::HashMap<u64, TokenAsk>,
    newest: std::collections::HashMap<TokenKey, u64>,
}

impl TokenAsks {
    /// Forgets ask `number`, and that it is its account's newest.
    fn forget(&mut self, key: &TokenKey, number: u64) -> Option<TokenAsk> {
        if self.newest.get(key) == Some(&number) {
            self.newest.remove(key);
        }
        self.under_way.remove(&number)
    }
}

/// The node and account a token ask is for.
type TokenKey = (NodeId, GitAccountId);
/// A token ask's answer, once it is done.
type TokenAnswer = Option<Result<String, String>>;

/// One token ask under way.
struct TokenAsk {
    /// How many callers wait on it: once none does, it is stopped.
    waiters: usize,
    shared: Arc<TokenShared>,
    answer: tokio::sync::watch::Receiver<TokenAnswer>,
    asking: tokio::task::AbortHandle,
}

/// One caller waiting on a token ask: when it stops waiting (told, out of
/// time, or dropped) and was the last, the ask is stopped and forgotten.
struct TokenWaiter {
    asks: Arc<std::sync::Mutex<TokenAsks>>,
    key: TokenKey,
    number: u64,
}

impl Drop for TokenWaiter {
    fn drop(&mut self) {
        let mut asks = self.asks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(ask) = asks.under_way.get_mut(&self.number) else { return };
        ask.waiters = ask.waiters.saturating_sub(1);
        if ask.waiters == 0 {
            ask.asking.abort();
            asks.forget(&self.key, self.number);
        }
    }
}

/// Why a forge's API was not reached: where its address leads to a cloud's
/// metadata or a link-local one ([`pill_gateway::guard`]), so said.
fn not_reached(url: &str, err: &(dyn std::error::Error + 'static)) -> String {
    match pill_gateway::guard::is_off_limits(err) {
        true => format!("{url}: {}", pill_gateway::guard::OFF_LIMITS),
        false => format!("{url}: {err}"),
    }
}

impl Forges {
    pub fn new(files: Arc<Files>, setup: Arc<Setup>, keys: Arc<Keys>, clis: Vec<ForgeCli>, trusted: Vec<PathBuf>) -> Arc<Forges> {
        Arc::new(Forges { files, setup, keys, clis, trusted, client: tokio::sync::OnceCell::new(), token_asks: Arc::default() })
    }

    async fn client(&self) -> Result<&Https, String> {
        let made = self
            .client
            .get_or_init(|| async {
                let trusted = self.trusted.clone();
                tokio::task::spawn_blocking(move || crate::decisions::https(&trusted)).await.unwrap_or_else(|err| Err(err.to_string()))
            })
            .await;
        made.as_ref().map_err(Clone::clone)
    }

    /// What the forge says of a pull request now, through the account's
    /// node or the forge's API.
    pub async fn read(&self, link: &PrLink, account: &GitAccount) -> Result<Read, String> {
        let forge = forge_of(&self.clis, account).ok_or_else(|| format!("no forge shape for {} ({})", account.host, account.forge.as_str()))?;
        match &account.sign_in {
            GitSignIn::Cli { node, .. } => self.read_by_cli(forge, node, account, link).await,
            GitSignIn::App { secret_ref, .. } => self.read_by_api(forge, secret_ref, account, link).await,
        }
    }

    /// The repository's clone on the node, where the node last found one:
    /// its tool is run there.
    fn folder_on(&self, node: &NodeId, account: &GitAccount, repo: &str) -> String {
        let Some(found) = self.setup.last(node) else { return String::new() };
        let wanted = repo.trim_end_matches(".git").to_ascii_lowercase();
        found
            .repos
            .iter()
            .find(|seen| {
                let host = seen.host.as_deref().is_some_and(|host| host.eq_ignore_ascii_case(&account.host));
                let remote = seen.remote.as_deref().map(|remote| remote.trim_end_matches('/').trim_end_matches(".git").to_ascii_lowercase()).unwrap_or_default();
                host && (remote.ends_with(&format!("/{wanted}")) || remote.ends_with(&format!(":{wanted}")))
            })
            .map(|seen| seen.path.clone())
            .unwrap_or_default()
    }

    async fn read_by_cli(&self, forge: &ForgeCli, node: &NodeId, account: &GitAccount, link: &PrLink) -> Result<Read, String> {
        let folder = self.folder_on(node, account, &link.repo);
        let order = |call: &str| ForgeOrder {
            id: String::new(),
            cli: forge.clone(),
            call: call.to_owned(),
            repo: folder.clone(),
            pr: link.number.to_string(),
            host: Some(account.host.clone()),
            slug: Some(link.repo.clone()),
        };
        if !forge.calls.contains_key("pr") {
            return Err(format!("{} has no `pr` call in its shape", forge.cli));
        }
        let said = self.files.forge(node, order("pr")).await?;
        let pr = said.items.into_iter().next().filter(|item| item.values().any(|value| !value.is_null()));
        let Some(pr) = pr else {
            return Err(said.error.unwrap_or_else(|| format!("{} said nothing of pull request {}", forge.cli, link.number)));
        };
        let mut read = Read { pr: Some(pr), ..Read::default() };
        for call in AFTER_PR {
            if !forge.calls.contains_key(call) {
                continue;
            }
            // A tool that says a check failed may exit with an error and
            // still list them all.
            let items = match self.files.forge(node, order(call)).await {
                Ok(said) => said.items,
                Err(_) => continue,
            };
            match call {
                "checks" => read.checks = items,
                "comments" => read.comments = items,
                _ => read.reviews = items,
            }
        }
        Ok(read)
    }

    fn token(&self, secret_ref: &str) -> Result<String, String> {
        self.keys.secret(secret_ref).map(|(value, _)| value).filter(|value| !value.trim().is_empty()).ok_or_else(|| format!("nothing is kept under the name `{secret_ref}`"))
    }

    /// Where the forge's API is for an account.
    pub(crate) fn base(api: &pill_proto::wire::ForgeApi, account: &GitAccount) -> String {
        if let Some(own) = api.hosts.get(&account.host.to_ascii_lowercase()) {
            if account.base_url.is_none() {
                return own.trim_end_matches('/').to_owned();
            }
        }
        let base_url = account.base_url.clone().unwrap_or_else(|| format!("https://{}", account.host));
        api.base.replace("{base_url}", base_url.trim_end_matches('/')).replace("{host}", &account.host).trim_end_matches('/').to_owned()
    }

    async fn get(&self, url: &str, header: &str, value: &str) -> Result<Value, String> {
        let request = hyper::Request::get(url)
            .header(header, value)
            .header("accept", "application/json")
            .header("user-agent", "pill-hub")
            .body(Full::new(Bytes::new()))
            .map_err(|err| err.to_string())?;
        let client = self.client().await?;
        tokio::time::timeout(API_WAIT, async {
            let response = client.request(request).await.map_err(|err| not_reached(url, &err))?;
            let status = response.status();
            let body = Limited::new(response.into_body(), API_MOST).collect().await.map_err(|err| format!("{url}: {err}"))?.to_bytes();
            let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if !status.is_success() {
                let said = value.get("message").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| String::from_utf8_lossy(&body).chars().take(200).collect());
                return Err(format!("the forge answered {status}: {said}"));
            }
            Ok(value)
        })
        .await
        .map_err(|_| format!("{url} did not answer within {} s", API_WAIT.as_secs()))?
    }

    /// One call of a forge's API with `method` and, for a write, a JSON
    /// `body`, signed with `header: value`: its status and its answer read
    /// as JSON (none, an empty or unreadable answer), within [`API_WAIT`]
    /// and [`API_MOST`]. Never follows a redirect (the hub's client follows
    /// none); a status that is no success is the caller's to read. A
    /// reason never names the token: the value is sent as a sensitive
    /// header and is in no reason.
    pub(crate) async fn send_json(&self, method: hyper::Method, url: &str, header: &str, value: &str, body: Option<&Value>) -> Result<(u16, Value), String> {
        let mut signed = hyper::header::HeaderValue::from_str(value).map_err(|_| "the forge's token cannot go in a header".to_owned())?;
        signed.set_sensitive(true);
        let mut builder = hyper::Request::builder().method(method).uri(url).header(header, signed).header("accept", "application/json").header("user-agent", "pill-hub");
        let bytes = match body {
            Some(body) => {
                builder = builder.header("content-type", "application/json");
                Bytes::from(serde_json::to_vec(body).map_err(|err| err.to_string())?)
            }
            None => Bytes::new(),
        };
        let request = builder.body(Full::new(bytes)).map_err(|_| format!("{url} cannot be asked"))?;
        let client = self.client().await?;
        tokio::time::timeout(API_WAIT, async {
            let response = client.request(request).await.map_err(|err| scrub_forge_tokens(&not_reached(url, &err)))?;
            let status = response.status().as_u16();
            let body = Limited::new(response.into_body(), API_MOST).collect().await.map_err(|err| scrub_forge_tokens(&format!("{url}: {err}")))?.to_bytes();
            Ok((status, serde_json::from_slice(&body).unwrap_or(Value::Null)))
        })
        .await
        .map_err(|_| format!("{url} did not answer within {} s", API_WAIT.as_secs()))?
    }

    async fn api_call(&self, forge: &ForgeCli, account: &GitAccount, token: &str, call: &str, fill: &BTreeMap<String, String>) -> Result<Option<Vec<Item>>, String> {
        let api = forge.api.as_ref().ok_or_else(|| format!("no API shape for {}", forge.forge))?;
        let Some(shape) = api.calls.get(call) else { return Ok(None) };
        let mut path = shape.path.clone();
        for (key, value) in fill {
            path = path.replace(&format!("{{{key}}}"), value);
        }
        if path.contains('{') {
            // A field it needs was not read: nothing to ask.
            return Ok(None);
        }
        let url = format!("{}{}", Self::base(api, account), path);
        let answer = self.get(&url, &api.header, &api.auth.replace("{token}", token)).await?;
        Ok(Some(pick(&answer, shape.each.as_deref(), &shape.fields)))
    }

    async fn read_by_api(&self, forge: &ForgeCli, secret_ref: &str, account: &GitAccount, link: &PrLink) -> Result<Read, String> {
        let token = self.token(secret_ref)?;
        let mut fill = BTreeMap::from([
            ("slug".to_owned(), link.repo.clone()),
            ("slug_encoded".to_owned(), link.repo.replace('/', "%2F")),
            ("pr".to_owned(), link.number.to_string()),
        ]);
        let pr = self.api_call(forge, account, &token, "pr", &fill).await?.and_then(|items| items.into_iter().next()).ok_or_else(|| format!("no `pr` call in the API shape of {}", forge.forge))?;
        for (name, value) in &pr {
            if let Some(said) = text(Some(value)) {
                fill.entry(name.clone()).or_insert(said);
            }
        }
        let mut read = Read { pr: Some(pr), ..Read::default() };
        for call in AFTER_PR {
            let items = match self.api_call(forge, account, &token, call, &fill).await {
                Ok(Some(items)) => items,
                _ => continue,
            };
            match call {
                "checks" => read.checks = items,
                "comments" => read.comments = items,
                _ => read.reviews = items,
            }
        }
        Ok(read)
    }

    /// How an app sign-in is: who the forge says its token is.
    pub async fn check_app(&self, account: &GitAccount) -> GitAccountChecked {
        let checked = |state, reason: Option<String>| GitAccountChecked { git_account: account.id.clone(), state, reason };
        let GitSignIn::App { secret_ref, .. } = &account.sign_in else { return checked(account.state, account.reason.clone()) };
        let token = match self.token(secret_ref) {
            Ok(token) => token,
            Err(why) => return checked(GitAccountState::Failing, Some(why)),
        };
        self.check_token(account, &token, &format!("the token kept as `{secret_ref}`")).await
    }

    /// Asks the forge who `token` is, for an app sign-in: a token pasted
    /// in Settings and checked before it is kept. `said_as` names the
    /// token in a reason.
    pub async fn check_token(&self, account: &GitAccount, token: &str, said_as: &str) -> GitAccountChecked {
        let checked = |state, reason: Option<String>| GitAccountChecked { git_account: account.id.clone(), state, reason };
        let Some(forge) = forge_of(&self.clis, account) else {
            return checked(GitAccountState::Failing, Some(format!("no forge shape for {}", account.forge.as_str())));
        };
        match self.api_call(forge, account, token, "user", &BTreeMap::new()).await {
            Ok(Some(items)) => match items.first().and_then(|item| text(item.get("login"))) {
                Some(login) if login.eq_ignore_ascii_case(&account.login) => checked(GitAccountState::Ok, None),
                Some(login) => checked(GitAccountState::Failing, Some(format!("{said_as} is {login}'s, not {}'s", account.login))),
                None => checked(GitAccountState::Failing, Some("the forge did not say who the token is".into())),
            },
            Ok(None) => checked(GitAccountState::Failing, Some(format!("no `user` call in the API shape of {}", forge.forge))),
            Err(why) => checked(GitAccountState::Failing, Some(why)),
        }
    }

    /// The sign-in a CLI account's tool holds on its node, read through its
    /// shape's `token` call and handed to the hub to clone with for one
    /// seeding: kept nowhere, never logged. Waited on for at most `within`
    /// (and never past [`TOKEN_WAIT`], but for a moment to hear its ask's
    /// last reason). A node revoked, away or slow, a tool with no
    /// `token` call, or one signed in as someone else is a reason that
    /// says what to do, naming no token. An ask that fails for a while (its
    /// node away or not answering, the forge or network down a moment) is asked again,
    /// as [`TokenRetry::PROD`] says, within the same wait; a refusal never
    /// is. Callers asking for the same account's token at once share one
    /// ask, each waiting for at most its own `within` (the caller whose wait
    /// is the ask's own given a moment more to hear its last reason); one
    /// arriving when that ask is stale starts a fresh one. None is kept
    /// after.
    pub(crate) async fn cli_token(&self, account: &GitAccount, node_name: &str, within: Duration) -> Result<String, String> {
        self.cli_token_with(TokenRetry::PROD, account, node_name, within).await
    }

    pub(crate) async fn cli_token_with(&self, retry: TokenRetry<'_>, account: &GitAccount, node_name: &str, within: Duration) -> Result<String, String> {
        let GitSignIn::Cli { node, program } = &account.sign_in else {
            return Err(format!("Git account {}@{} does not sign in with a CLI", account.login.trim(), account.host.trim()));
        };
        let host = account.host.trim();
        let forge = forge_of(&self.clis, account);
        let cli = match (program.trim(), forge) {
            ("", Some(forge)) => forge.cli.clone(),
            ("", None) => "its CLI".to_owned(),
            (named, _) => named.to_owned(),
        };
        let Some(forge) = forge.filter(|forge| forge.calls.contains_key("token")) else {
            return Err(format!("{cli} cannot hand over its sign-in for cloud sandbox seeding on {host}; add an app/token Git account in Settings for private repositories"));
        };
        match self.keys.nodes().iter().find(|paired| paired.id == *node) {
            Some(paired) if paired.revoked => {
                return Err(format!("{node_name} is revoked, so {cli} there cannot give a token for {host}; pair it again or switch this Git account to an app/token sign-in"));
            }
            Some(_) => {}
            None => return Err(format!("{node_name} is not a paired machine, so {cli} there cannot give a token for {host}; switch this Git account to an app/token sign-in")),
        }
        let order = ForgeOrder { id: String::new(), cli: forge.clone(), call: "token".into(), repo: String::new(), pr: String::new(), host: Some(host.to_owned()), slug: None };
        let within = within.min(TOKEN_WAIT);
        let until = tokio::time::Instant::now() + within;
        let key = (node.clone(), account.id.clone());
        let (mut answer, shared, _waiter) = {
            let mut asks = self.token_asks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = tokio::time::Instant::now();
            let joining = asks.newest.get(&key).copied().filter(|number| asks.under_way.get(number).is_some_and(|ask| ask.shared.worth_joining(now)));
            let number = match joining {
                Some(number) => {
                    // One under way and not stale: wait on it, keeping it
                    // going as long as this caller waits.
                    let ask = asks.under_way.get_mut(&number).expect("joined while locked");
                    ask.waiters += 1;
                    ask.shared.until.raise(until);
                    number
                }
                None => {
                    // None, or a stale one left to its own callers: a fresh
                    // ask, the newest from now on.
                    let number = asks.next;
                    asks.next += 1;
                    let (tell, answer) = tokio::sync::watch::channel(None);
                    let shared = Arc::new(TokenShared { until: Until::new(until), asks_most: 1 + retry.backoffs.len(), attempt_most: retry.attempt_most, asked: std::sync::Mutex::new(Asked { count: 0, newest: now, newest_running: false }) });
                    let asking = tokio::spawn(Self::ask_cli_token(
                        CliTokenAsk {
                            files: self.files.clone(),
                            node: node.clone(),
                            order,
                            account: account.clone(),
                            node_name: node_name.to_owned(),
                            cli: cli.clone(),
                            backoffs: retry.backoffs.to_vec(),
                            attempt_most: retry.attempt_most,
                            attempt_least: retry.attempt_least,
                            shared: shared.clone(),
                        },
                        self.token_asks.clone(),
                        (key.clone(), number),
                        tell,
                    ))
                    .abort_handle();
                    asks.under_way.insert(number, TokenAsk { waiters: 1, shared, answer, asking });
                    asks.newest.insert(key.clone(), number);
                    number
                }
            };
            let ask = &asks.under_way[&number];
            (ask.answer.clone(), ask.shared.clone(), TokenWaiter { asks: self.token_asks.clone(), key, number })
        };
        fn heard(said: Result<tokio::sync::watch::Ref<'_, TokenAnswer>, tokio::sync::watch::error::RecvError>) -> TokenAnswer {
            said.ok().and_then(|said| (*said).clone())
        }
        let mut told = tokio::time::timeout_at(until, answer.wait_for(Option::is_some)).await.map(heard);
        // Out of time just as the ask is (its wait is this caller's): a
        // moment more to hear its last reason, not only that it was slow.
        if told.is_err() && shared.until.get() <= until {
            told = tokio::time::timeout(TOKEN_TELL_GRACE, answer.wait_for(Option::is_some)).await.map(heard);
        }
        // Out of time, or the ask stopped with no answer.
        told.ok().flatten().unwrap_or_else(|| Err(format!("{cli} on {node_name} timed out while retrieving a token")))
    }

    /// Asks a node's CLI for a token, as [`Forges::cli_token`] shares one
    /// ask: until it is done or the latest wait on it ends. Its entry is
    /// taken away first, then its answer told to those waiting on it.
    async fn ask_cli_token(ask: CliTokenAsk, asks: Arc<std::sync::Mutex<TokenAsks>>, (key, number): (TokenKey, u64), tell: tokio::sync::watch::Sender<TokenAnswer>) {
        let CliTokenAsk { files, node, order, account, node_name, cli, backoffs, attempt_most, attempt_least, shared } = ask;
        let retry = TokenRetry { backoffs: &backoffs, attempt_most, attempt_least };
        // A machine that went away and is back (it restarted under the ask) is
        // not offline: asked again, as one that did not answer in time.
        let judge = |answer| match answer {
            Some(Err(why)) if why == crate::files::MACHINE_WENT_AWAY && files.node_online(&node) => judge_cli_answer(&account, &node_name, &cli, Some(Err(crate::files::MACHINE_DID_NOT_ANSWER.to_owned()))),
            answer => judge_cli_answer(&account, &node_name, &cli, answer),
        };
        let ask = || {
            let number = {
                let mut asked = shared.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *asked = Asked { count: asked.count + 1, newest: tokio::time::Instant::now(), newest_running: true };
                asked.count
            };
            let (shared, asking) = (shared.clone(), files.forge(&node, order.clone()));
            async move {
                let answer = asking.await;
                let mut asked = shared.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if asked.count == number {
                    asked.newest_running = false;
                }
                answer
            }
        };
        let got = ask_until(retry, &shared.until, ask, judge).await;
        asks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).forget(&key, number);
        tell.send_replace(Some(got));
    }

    /// A forge profile's own Git token, asked of the machine that keeps the
    /// profile ([`pill_proto::integrations_exec::IntegrationOp::ProfileGitToken`]):
    /// its kept token, else its CLI's sign-in in the profile's folder. Held
    /// by the caller for one clone or push alone. Refused at once for a
    /// machine that is from before it or away: the caller signs in as the
    /// profile's Git settings say instead. A reason names no token.
    ///
    /// Whose token it is is not checked: its machine answers with no login,
    /// and a profile's check that passed says that its sign-in works, never
    /// whose it is. A Git account moved onto the member's one profile with no
    /// label on its host fills the label with its own login
    /// (`same_account_profile` in `pill_record`), so that label is taken on
    /// trust until the member writes one.
    #[allow(clippy::too_many_arguments)] // The profile by its id and by its folder, and where it is.
    pub(crate) async fn profile_token(&self, node: &NodeId, node_name: &str, id: &pill_proto::IntegrationProfileId, integration_id: &str, profile: &str, host: &str, within: Duration) -> Result<String, String> {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
        match check_feature_or_away(|| self.files.node_online(node), || self.files.hands_git_tokens(node)) {
            FeatureGate::Supported => {}
            FeatureGate::Away => return Err(format!("{node_name} is away")),
            FeatureGate::Unsupported => return Err(format!("{node_name} runs a pill.dev from before forge profiles' Git tokens")),
        }
        let op = IntegrationOp::ProfileGitToken { integration_id: integration_id.to_owned(), profile: profile.to_owned(), host: Some(host.trim().to_owned()).filter(|h| !h.is_empty()), checked: Some(self.files.git_token_checked(id, host).await) };
        match self.files.integration_for_profile(node, Some(id), op, within.min(TOKEN_WAIT)).await {
            Ok(IntegrationResult::GitToken { token }) => {
                let token = token.expose().trim();
                if token.is_empty() || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err(format!("{node_name} gave something that is not a token for {integration_id} profile {profile}"));
                }
                Ok(token.to_owned())
            }
            Ok(IntegrationResult::Refused { reason }) => Err(format!("{node_name} gave no token for {integration_id} profile {profile}: {}", reason.chars().take(NOTE_MOST).collect::<String>())),
            Ok(_) => Err(format!("{node_name} answered something else when asked for {integration_id} profile {profile}'s token")),
            Err(why) => Err(why),
        }
    }

    /// The forge shapes.
    pub fn clis(&self) -> &[ForgeCli] {
        &self.clis
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::GitCliFound;
    use pill_proto::{Forge, Revision};
    use serde_json::json;

    fn id<T: std::str::FromStr>(prefix: &str) -> T
    where
        T::Err: std::fmt::Debug,
    {
        format!("{prefix}01ARZ3NDEKTSV4RRFFQ69G5FAV").parse().unwrap()
    }

    /// SEC-3A M-19: a forge's address leads nowhere near the hub's machine's
    /// own credentials, and the reason says so. One on the local network, or
    /// on this machine, is asked as ever (here: nobody listens).
    #[tokio::test]
    async fn a_forge_at_a_metadata_address_is_never_asked() {
        let client = crate::decisions::https(&[]).unwrap();
        let ask = |url: &'static str| {
            let asked = client.request(hyper::Request::get(url).body(Full::new(Bytes::new())).unwrap());
            async move { not_reached(url, &asked.await.expect_err("not reached")) }
        };
        for url in ["http://169.254.169.254/latest/meta-data", "https://169.254.169.254/api/v4/user", "http://[fd00:ec2::254]/", "http://[fe80::1]/"] {
            assert!(ask(url).await.contains(pill_gateway::guard::OFF_LIMITS), "{url}");
        }
        let here = ask("http://127.0.0.1:1/api/v4/user").await;
        assert!(!here.contains(pill_gateway::guard::OFF_LIMITS), "{here}");
    }

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn account(sign_in: GitSignIn) -> GitAccount {
        GitAccount {
            id: id("gac_"),
            forge: Forge::Other,
            host: "forge.invalid".into(),
            base_url: Some("https://forge.invalid".into()),
            login: "someone".into(),
            sign_in,
            reach: Default::default(),
            state: GitAccountState::Unchecked,
            reason: None,
            moved_onto: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    #[test]
    fn a_moved_accounts_pull_requests_are_read_as_its_profile_signs_in() {
        let node: NodeId = id("nod_");
        let legacy = account(GitSignIn::App { secret_ref: "git:old".into(), how: Default::default() });
        let profile: pill_proto::IntegrationProfileRow = serde_json::from_value(json!({
            "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV", "integration_id": "git", "name": "Mine", "slug": "mine",
            "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0,
            "git_config": { "forge": "other", "legacy_git_account": legacy.id, "sign_in": { "kind": "cli", "node": node, "program": "fj" } },
        }))
        .unwrap();
        let read = as_its_profile(&legacy, std::slice::from_ref(&profile));
        assert_eq!(read.sign_in, GitSignIn::Cli { node: node.clone(), program: "fj".into() });
        assert_eq!((read.id, read.host, read.login), (legacy.id.clone(), legacy.host.clone(), legacy.login.clone()));
        // Not moved: as the Git screen says.
        assert_eq!(as_its_profile(&legacy, &[]), legacy);
    }

    #[test]
    fn a_cli_account_is_ok_only_when_its_tool_is_signed_in_to_its_host_as_its_login() {
        let account = account(GitSignIn::Cli { node: id("nod_"), program: "a-tool".into() });
        let seen = |host: Option<&str>, login: Option<&str>| GitCliFound {
            forge: "other".into(),
            cli: "a-tool".into(),
            installed: true,
            host: host.map(str::to_owned),
            login: login.map(str::to_owned),
            ..GitCliFound::default()
        };
        let found = |git: Vec<GitCliFound>| FoundFrame { git, ..FoundFrame::default() };
        let said = |frame: FoundFrame| found_account(&account, &frame, "the laptop").unwrap();
        assert_eq!(said(found(vec![seen(Some("FORGE.invalid"), Some("Someone"))])).state, GitAccountState::Ok);
        let other = said(found(vec![seen(Some("forge.invalid"), Some("another"))]));
        assert_eq!((other.state, other.reason.as_deref()), (GitAccountState::Failing, Some("a-tool on the laptop is signed in to forge.invalid as another, not someone")));
        let elsewhere = said(found(vec![seen(Some("elsewhere.invalid"), Some("someone"))]));
        assert_eq!(elsewhere.reason.as_deref(), Some("a-tool on the laptop is not signed in to forge.invalid"));
        let missing = said(found(vec![GitCliFound { installed: false, ..seen(None, None) }]));
        assert_eq!(missing.reason.as_deref(), Some("a-tool is not on the laptop"));
        assert!(found_account(&super::tests::account(GitSignIn::App { secret_ref: "k".into(), how: Default::default() }), &found(vec![]), "x").is_none());
    }

    #[test]
    fn what_a_forge_says_becomes_the_records_pull_request() {
        let read = Read {
            pr: Some(item(json!({ "number": 12, "title": "Launch page", "url": "https://forge.invalid/someone/app/pull/12", "state": "OPEN", "draft": false, "head": "launch-page" }))),
            checks: vec![
                item(json!({ "name": "unit tests", "state": "FAILURE", "link": "https://ci.invalid/1", "lines": [{ "path": "src/page.ts", "line": 4, "message": "expected 2" }] })),
                item(json!({ "name": "unit tests", "state": "SUCCESS" })),
                item(json!({ "name": "lint", "state": null, "status": "in_progress" })),
                item(json!({ "name": "deploy", "state": "skipped" })),
            ],
            comments: vec![
                item(json!({ "author": "reviewer", "body": "Say why here.", "path": "src/page.ts", "line": 6, "start": 5, "at": "2026-11-22T10:00:00Z" })),
                item(json!({ "author": "bot", "body": "assigned", "system": true })),
            ],
            reviews: vec![item(json!({ "author": "reviewer", "body": "", "verdict": "CHANGES_REQUESTED", "at": "2026-11-22T10:01:00.500+00:00" }))],
        };
        let checked = checked(&id("prl_"), &read).unwrap();
        assert_eq!(checked.state, PrState::Open);
        assert_eq!((checked.title.as_deref(), checked.branch.as_deref()), (Some("Launch page"), Some("launch-page")));
        let states: Vec<(&str, CheckState)> = checked.checks.iter().map(|check| (check.name.as_str(), check.state)).collect();
        assert_eq!(states, vec![("unit tests", CheckState::Failed), ("lint", CheckState::Running), ("deploy", CheckState::Skipped)]);
        assert_eq!(checked.checks[0].lines, vec![LineNote { path: "src/page.ts".into(), line: 4, end_line: None, text: "expected 2".into() }]);
        assert_eq!(checked.reviews.len(), 2, "the system note is left out: {:?}", checked.reviews);
        assert_eq!((checked.reviews[0].verdict, checked.reviews[0].at), (Some(ReviewVerdict::ChangesRequested), Some(1_795_341_660_500)));
        assert_eq!(checked.reviews[1].on, Some(LineNote { path: "src/page.ts".into(), line: 5, end_line: Some(6), text: "Say why here.".into() }));

        assert_eq!(pr_state(&item(json!({ "state": "closed", "merged": true }))), PrState::Merged);
        assert_eq!(pr_state(&item(json!({ "state": "opened", "draft": true }))), PrState::Draft);
        assert_eq!(pr_state(&item(json!({ "state": "locked" }))), PrState::Closed);
        assert!(super::checked(&id("prl_"), &Read::default()).is_none());
    }

    #[test]
    fn a_fork_pull_request_is_known_by_every_shipped_shape() {
        let forges = crate::forges::load(None).unwrap();
        let shape = |forge: &str| forges.iter().find(|cli| cli.forge == forge).unwrap();
        let fork_by_cli = |forge: &str, answer: Value| pr_fork(&pick(&answer, None, &shape(forge).calls["pr"].fields)[0]);
        let fork_by_api = |forge: &str, answer: Value| pr_fork(&pick(&answer, None, &shape(forge).api.as_ref().unwrap().calls["pr"].fields)[0]);

        // GitHub's CLI says it outright; its API by the head and base
        // repositories' ids, a deleted fork's head repository null.
        assert_eq!(fork_by_cli("github", json!({ "headRefName": "feat/x", "isCrossRepository": true })), Some(true));
        assert_eq!(fork_by_cli("github", json!({ "headRefName": "feat/x", "isCrossRepository": false })), Some(false));
        let github = |head: Value| json!({ "head": { "ref": "feat/x", "repo": head }, "base": { "ref": "main", "repo": { "id": 7, "full_name": "acme/site" } } });
        assert_eq!(fork_by_api("github", github(json!({ "id": 7, "full_name": "acme/site" }))), Some(false));
        assert_eq!(fork_by_api("github", github(json!({ "id": 9, "full_name": "stranger/site" }))), Some(true));
        assert_eq!(fork_by_api("github", github(Value::Null)), Some(true), "a deleted fork");
        // GitLab, CLI and API alike, by the source and target projects.
        let gitlab = |source: u64| json!({ "iid": 3, "source_branch": "feat/x", "source_project_id": source, "target_project_id": 11 });
        assert_eq!(fork_by_cli("gitlab", gitlab(11)), Some(false));
        assert_eq!(fork_by_cli("gitlab", gitlab(12)), Some(true));
        assert_eq!(fork_by_api("gitlab", gitlab(11)), Some(false));
        assert_eq!(fork_by_api("gitlab", gitlab(12)), Some(true));
        // Forgejo and Gitea by the head and base repositories' ids.
        let forgejo = |head: u64| json!({ "head": { "ref": "feat/x", "repo_id": head }, "base": { "ref": "main", "repo_id": 5 } });
        assert_eq!(fork_by_api("forgejo", forgejo(5)), Some(false));
        assert_eq!(fork_by_api("forgejo", forgejo(6)), Some(true));

        // A shape that says neither leaves it unknown; so does one whose
        // answer lacks the base.
        assert_eq!(pr_fork(&item(json!({ "head": "feat/x" }))), None);
        assert_eq!(pr_fork(&item(json!({ "head_repo": "acme/site" }))), None);
        assert_eq!(pr_fork(&item(json!({ "head_repo": "Acme/Site", "base_repo": "acme/site" }))), Some(false));
        assert_eq!(pr_fork(&item(json!({ "fork": "TRUE" }))), Some(true));
        assert_eq!(pr_fork(&item(json!({ "fork": "maybe", "head_repo": 1, "base_repo": 1 }))), Some(false));

        // What the forge says reaches the record's `hub.pr_checked`, and a
        // row that does not yet hold it is not the same.
        let read = |fork: Value| Read { pr: Some(item(json!({ "number": 12, "state": "OPEN", "head": "feat/x", "fork": fork }))), ..Read::default() };
        let checked_fork = checked(&id("prl_"), &read(json!(true))).unwrap();
        assert_eq!((checked_fork.branch.as_deref(), checked_fork.fork), (Some("feat/x"), Some(true)));
        assert_eq!(checked(&id("prl_"), &read(Value::Null)).unwrap().fork, None);
        let mut row = PrLink {
            id: id("prl_"),
            git_account: id("gac_"),
            repo: "acme/site".into(),
            number: 12,
            url: String::new(),
            item: None,
            thread: None,
            project: None,
            wall: None,
            title: String::new(),
            branch: Some("feat/x".into()),
            fork: None,
            state: PrState::Open,
            checks: Vec::new(),
            reviews: Vec::new(),
            checked_at: Some(1),
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        assert!(!same(&row, &checked_fork), "a row read before forks were known is read again");
        row.fork = Some(true);
        assert!(same(&row, &checked_fork));
        assert!(same(&row, &checked(&id("prl_"), &read(Value::Null)).unwrap()), "a shape that does not say keeps what was said");
    }

    #[test]
    fn failing_lines_and_line_comments_become_notes_on_the_changed_files() {
        let link = PrLink {
            id: id("prl_"),
            git_account: id("gac_"),
            repo: "someone/app".into(),
            number: 12,
            url: "https://forge.invalid/someone/app/pull/12".into(),
            item: None,
            thread: None,
            project: None,
            wall: None,
            title: String::new(),
            branch: None,
            fork: None,
            state: PrState::Open,
            checks: vec![
                PrCheck {
                    name: "unit tests".into(),
                    state: CheckState::Failed,
                    url: Some("https://ci.invalid/1".into()),
                    lines: vec![
                        LineNote { path: "src/page.ts".into(), line: 4, end_line: None, text: "expected 2".into() },
                        LineNote { path: "src/elsewhere.ts".into(), line: 1, end_line: None, text: "not changed".into() },
                    ],
                },
                PrCheck { name: "lint".into(), state: CheckState::Passed, url: None, lines: vec![LineNote { path: "src/page.ts".into(), line: 9, end_line: None, text: "old".into() }] },
            ],
            reviews: vec![
                PrReview { by: "reviewer".into(), verdict: None, text: "Say why.".into(), on: Some(LineNote { path: "src/page.ts".into(), line: 2, end_line: Some(3), text: "Say why.".into() }), at: None },
                PrReview { by: "reviewer".into(), verdict: Some(ReviewVerdict::Approved), text: String::new(), on: None, at: None },
            ],
            checked_at: Some(1),
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        let files = vec![ChangedFile { path: "src/page.ts".into(), status: "modified".into(), ..ChangedFile::default() }];
        let notes = notes(&[link], &files);
        let said: Vec<(u32, &str, &str)> = notes.iter().map(|note| (note.line, note.kind.as_str(), note.text.as_str())).collect();
        assert_eq!(said, vec![(2, "review", "Say why."), (4, "check", "expected 2")]);
        assert_eq!((notes[1].by.as_deref(), notes[1].link.as_deref()), (Some("unit tests"), Some("https://ci.invalid/1")));
        assert_eq!(notes[0].end_line, Some(3));
    }

    #[test]
    fn times_read_with_fractions_and_offsets() {
        assert_eq!(millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(millis("2026-11-22T10:01:00.500+00:00"), Some(1_795_341_660_500));
        assert_eq!(millis("2026-11-22T14:01:00+04:00"), millis("2026-11-22T10:01:00Z"));
        assert_eq!(millis("not a time"), None);
    }

    #[test]
    fn the_shipped_github_shape_asks_its_cli_for_a_token_by_host() {
        let shapes = crate::forges::load(None).unwrap();
        let github = shapes.iter().find(|shape| shape.forge == "github").unwrap();
        let call = github.calls.get("token").expect("a `token` call");
        assert_eq!(call.args, ["auth", "status", "--json", "hosts", "--show-token", "--hostname", "{host}"]);
        assert_eq!(call.fields.get("hosts").map(String::as_str), Some("hosts"));
        assert!(call.each.is_none());
        // As the node reads what `gh` writes.
        let said = json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "host": "github.com", "login": "octo", "token": "gho_fromTheCli1" }] } });
        let items = pick(&said, call.each.as_deref(), &call.fields);
        let mut account = account(GitSignIn::Cli { node: id("nod_"), program: "gh".into() });
        (account.host, account.login) = ("github.com".into(), "octo".into());
        assert_eq!(extract_cli_token(&account, "the laptop", "gh", &items).unwrap(), "gho_fromTheCli1");
    }

    #[test]
    fn a_cli_token_is_the_one_for_its_host_and_login_and_a_reason_names_none() {
        let mut account = account(GitSignIn::Cli { node: id("nod_"), program: "gh".into() });
        (account.host, account.login) = ("github.com".into(), "Octo".into());
        let said = |hosts: Value| vec![item(json!({ "hosts": hosts }))];
        let take = |items: &[Item]| extract_cli_token(&account, "the laptop", "gh", items);

        // Several accounts on its host: its own login (in any case), signed
        // in and active, first.
        let several = said(json!({ "GitHub.com": [
            { "state": "success", "active": true, "login": "someone-else", "token": "gho_otherActive" },
            { "state": "success", "active": false, "login": "octo", "token": "gho_octoInactive" },
            { "state": "success", "active": true, "login": "OCTO", "token": "gho_octoActive" }
        ], "elsewhere.invalid": [{ "state": "success", "active": true, "login": "octo", "token": "gho_elsewhere" }] }));
        assert_eq!(take(&several).unwrap(), "gho_octoActive");
        // Signed in but not active: still its own.
        let inactive = said(json!({ "github.com": [{ "state": "success", "active": false, "login": "octo", "token": " gho_octoInactive " }] }));
        assert_eq!(take(&inactive).unwrap(), "gho_octoInactive");
        // A failing account is passed over for one that works.
        let mixed = said(json!({ "github.com": [
            { "state": "error", "active": true, "login": "octo", "token": "gho_stale", "error": "bad credentials" },
            { "state": "success", "active": false, "login": "octo", "token": "gho_good" }
        ] }));
        assert_eq!(take(&mixed).unwrap(), "gho_good");

        // Only another login on its host.
        let other = take(&said(json!({ "github.com": [{ "state": "success", "active": true, "login": "someone-else", "token": "gho_notMine123" }] }))).unwrap_err();
        assert_eq!(other, "gh on the laptop is signed in to github.com as someone-else, not Octo");
        // Not on its host at all.
        let nowhere = take(&said(json!({ "elsewhere.invalid": [{ "state": "success", "login": "octo", "token": "gho_elsewhere1" }] }))).unwrap_err();
        assert_eq!(nowhere, "gh on the laptop is not signed in to github.com");
        assert_eq!(take(&said(json!({}))).unwrap_err(), "gh on the laptop is not signed in to github.com");
        assert_eq!(take(&[]).unwrap_err(), "gh on the laptop is not signed in to github.com");
        // Its own, failing: said, with no token in what is said.
        let failing = take(&said(json!({ "github.com": [{ "state": "error", "active": true, "login": "octo", "token": "gho_leakyStale9", "error": "token gho_leakyStale9 is invalid" }] }))).unwrap_err();
        assert!(failing.starts_with("gh on the laptop cannot sign in to github.com as Octo (error)"), "{failing}");
        assert!(!failing.contains("gho_leakyStale9") && failing.contains("[redacted]"), "{failing}");
        assert!(failing.chars().count() <= NOTE_MOST + 1);

        // A token with a line break, NUL or nothing in it is none.
        for bad in ["gho_two\nlines", "gho_ret\rurn", "gho_nul\0", "   ", ""] {
            let why = take(&said(json!({ "github.com": [{ "state": "success", "active": true, "login": "octo", "token": bad }] }))).unwrap_err();
            assert_eq!(why, "gh on the laptop gave no usable token for github.com as Octo", "{bad:?}");
            if bad.trim().len() >= 4 {
                assert!(!why.contains(bad.trim()));
            }
        }

        // A token of its own: for its login, when it says one.
        assert_eq!(take(&[item(json!({ "token": "glpat-direct1" }))]).unwrap(), "glpat-direct1");
        assert_eq!(take(&[item(json!({ "token": "glpat-direct2", "login": "octo" }))]).unwrap(), "glpat-direct2");
        let wrong = take(&[item(json!({ "token": "glpat-direct3", "login": "mallory" }))]).unwrap_err();
        assert_eq!(wrong, "gh on the laptop is signed in to github.com as mallory, not Octo");
        let broken = take(&[item(json!({ "token": "glpat-x\ny" }))]).unwrap_err();
        assert!(broken.contains("no usable token") && !broken.contains("glpat-x"), "{broken}");

        // An account with no login takes the host's signed-in one.
        let mut anyone = account.clone();
        anyone.login = String::new();
        let items = said(json!({ "github.com": [{ "state": "success", "active": true, "login": "whoever", "token": "gho_whoever1" }] }));
        assert_eq!(extract_cli_token(&anyone, "the laptop", "gh", &items).unwrap(), "gho_whoever1");
    }

    #[test]
    fn a_cli_too_old_for_its_token_call_is_said_and_other_words_with_a_token_never_are() {
        use pill_proto::wire::ForgeFrame;
        let said = |error: &str, items: Vec<Item>| ForgeFrame { id: "f".into(), items, error: Some(error.into()) };
        let reason = |frame: &ForgeFrame| no_token_reason("gh", "the laptop", "github.com", "gh on the laptop is not signed in to github.com".into(), frame);
        let too_old = "gh on the laptop is too old to hand over its sign-in (needs gh 2.81+); update gh or switch this Git account to an app/token sign-in";

        // `gh` before 2.81: its refusal, then its usage; the node keeps the
        // last lines, the refusal among them or not.
        let whole = "unknown flag: --json\n\nUsage:  gh auth status [flags]\n\nFlags:\n  -a, --active            Display the active account only\n  -h, --hostname string   Check only a specific hostname's auth status\n  -t, --show-token        Display the auth token";
        assert_eq!(reason(&said(whole, Vec::new())), too_old);
        let last_lines = "Usage:  gh auth status [flags]\nFlags:\n-a, --active            Display the active account only\n-h, --hostname string   Check only a specific hostname's auth status\n-t, --show-token        Display the auth token";
        assert_eq!(reason(&said(last_lines, Vec::new())), too_old);
        assert_eq!(reason(&said("Unknown Flag: --JSON", vec![item(json!({ "hosts": null }))])), too_old, "in any case, with nothing read");

        // Anything else that mentions a token is never said back.
        let leaky = reason(&said("{\"hosts\":{\"github.com\":[{\"token\":\"gho_leakedViaStdout1\"}]}}", Vec::new()));
        assert_eq!(leaky, "gh on the laptop could not give a token for github.com: its answer is not shown, as it may hold a token");
        assert!(!leaky.contains("gho_leakedViaStdout1"));
        let plain = reason(&said("error connecting to api.github.com", Vec::new()));
        assert_eq!(plain, "gh on the laptop could not give a token for github.com: error connecting to api.github.com");
        // What was read says why itself.
        let read = said("exit status 1", vec![item(json!({ "hosts": { "github.com": [] } }))]);
        assert_eq!(reason(&read), "gh on the laptop is not signed in to github.com");
        let quiet = ForgeFrame { id: "f".into(), items: Vec::new(), error: None };
        assert_eq!(reason(&quiet), "gh on the laptop is not signed in to github.com");
    }

    /// A CLI whose shape has no `token` call, or a machine not paired, is
    /// refused at once: nothing is sent to any node.
    #[tokio::test(start_paused = true)]
    async fn a_cli_with_no_token_call_or_an_unpaired_machine_is_never_asked() {
        use crate::keys::{Kek, Keys};
        let dir = std::env::temp_dir().join(format!("pill-git-cli-token-{}", crate::keys::random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap());
        let outbox = crate::outbox::Outbox::default();
        let files = Files::new(outbox.clone(), keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let forges = Forges::new(files, Arc::new(Setup::with_forges(shapes.clone())), keys, shapes, Vec::new());
        let node: NodeId = id("nod_");
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);

        let mut glab = account(GitSignIn::Cli { node: node.clone(), program: "glab".into() });
        (glab.forge, glab.host, glab.base_url) = (Forge::Gitlab, "gitlab.com".into(), None);
        assert_eq!(
            forges.cli_token(&glab, "the laptop", Duration::from_secs(5)).await.unwrap_err(),
            "glab cannot hand over its sign-in for cloud sandbox seeding on gitlab.com; add an app/token Git account in Settings for private repositories"
        );
        let mut gh = account(GitSignIn::Cli { node: node.clone(), program: "gh".into() });
        (gh.forge, gh.host, gh.base_url) = (Forge::Github, "github.com".into(), None);
        assert_eq!(
            forges.cli_token(&gh, "the laptop", Duration::from_secs(5)).await.unwrap_err(),
            "the laptop is not a paired machine, so gh there cannot give a token for github.com; switch this Git account to an app/token sign-in"
        );
        assert!(sent.try_recv().is_err(), "nothing was sent to the node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A profile's token asked of a machine that is away says it is away,
    /// whatever is known of it still; one connected that never said it hands
    /// them is from before them. Neither is sent anything.
    #[tokio::test(start_paused = true)]
    async fn a_profiles_token_is_never_asked_of_a_machine_away_or_from_before() {
        use crate::keys::{Kek, Keys};
        let dir = std::env::temp_dir().join(format!("pill-git-profile-token-{}", crate::keys::random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap());
        let outbox = crate::outbox::Outbox::default();
        let files = Files::new(outbox.clone(), keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let forges = Forges::new(files.clone(), Arc::new(Setup::with_forges(shapes.clone())), keys, shapes, Vec::new());
        let node: NodeId = id("nod_");
        let profile: pill_proto::IntegrationProfileId = id("ipf_");
        let asked = async || forges.profile_token(&node, "the laptop", &profile, "github", "mine", "github.com", Duration::from_secs(5)).await.unwrap_err();

        // Never heard of since the hub started, then heard of and gone, then
        // forgotten too.
        assert_eq!(asked().await, "the laptop is away");
        let hands = [pill_proto::integrations_exec::INTEGRATION_GIT_TOKEN_FEATURE.to_owned()];
        files.note_features(&node, &hands, false);
        assert!(files.hands_git_tokens(&node));
        assert_eq!(asked().await, "the laptop is away");
        files.forget_features(&node);
        assert_eq!(asked().await, "the laptop is away");

        let (line, mut sent) = outbox.line();
        files.note_features(&node, &[], false);
        outbox.put(&node, 1, line);
        assert_eq!(asked().await, "the laptop runs a pill.dev from before forge profiles' Git tokens");
        assert!(sent.try_recv().is_err(), "nothing was sent to the node");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One scripted answer of a node to a token ask: none in time, or what
    /// it said.
    enum Said {
        Hang,
        Answer(Result<pill_proto::wire::ForgeFrame, String>),
        /// What it said, after a while.
        Late(Duration, Result<pill_proto::wire::ForgeFrame, String>),
    }

    fn late(after: Duration, said: Said) -> Said {
        match said {
            Said::Answer(answer) | Said::Late(_, answer) => Said::Late(after, answer),
            Said::Hang => Said::Hang,
        }
    }

    fn frame(items: Vec<Item>, error: Option<&str>) -> Said {
        Said::Answer(Ok(pill_proto::wire::ForgeFrame { id: "f".into(), items, error: error.map(str::to_owned) }))
    }

    fn hosts(entries: Value) -> Vec<Item> {
        vec![item(json!({ "hosts": { "github.com": entries } }))]
    }

    fn signed_in() -> Said {
        frame(hosts(json!([{ "state": "success", "active": true, "login": "octo", "token": "gho_retried1" }])), None)
    }

    fn failing(state: &str, error: &str) -> Said {
        frame(hosts(json!([{ "state": state, "active": true, "login": "octo", "token": "gho_leakyRetry9", "error": error }])), None)
    }

    /// Fast enough for a test: no wait in it is longer than 50 ms.
    const FAST: TokenRetry<'static> = TokenRetry { backoffs: &[Duration::from_millis(1), Duration::from_millis(1)], attempt_most: Duration::from_millis(50), attempt_least: Duration::from_millis(1) };

    /// Asks as `retry` says, the node answering as `script` does (and then
    /// hanging): what it came to, how many asks, and when each started.
    async fn ask_scripted(retry: TokenRetry<'_>, within: Duration, script: Vec<Said>) -> (Result<String, String>, Vec<tokio::time::Instant>) {
        let until = Until::new(tokio::time::Instant::now() + within);
        ask_scripted_until(retry, &until, script).await
    }

    /// As [`ask_scripted`], until `until` (which may be raised meanwhile).
    async fn ask_scripted_until(retry: TokenRetry<'_>, until: &Until, script: Vec<Said>) -> (Result<String, String>, Vec<tokio::time::Instant>) {
        let mut gh = account(GitSignIn::Cli { node: id("nod_"), program: "gh".into() });
        (gh.forge, gh.host, gh.login, gh.base_url) = (Forge::Github, "github.com".into(), "octo".into(), None);
        let script = std::sync::Mutex::new(script.into_iter());
        let started = std::sync::Mutex::new(Vec::new());
        let ask = || {
            started.lock().unwrap().push(tokio::time::Instant::now());
            let next = script.lock().unwrap().next().unwrap_or(Said::Hang);
            async move {
                match next {
                    Said::Hang => std::future::pending().await,
                    Said::Answer(answer) => answer,
                    Said::Late(after, answer) => {
                        tokio::time::sleep(after).await;
                        answer
                    }
                }
            }
        };
        let got = ask_until(retry, until, ask, |answer| judge_cli_answer(&gh, "the laptop", "gh", answer)).await;
        (got, started.into_inner().unwrap())
    }

    /// A token ask that fails for a while (no answer in time, the node slow,
    /// the forge or the network down a moment) is asked again, and the
    /// token taken from the ask that gives it.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_that_fails_for_a_while_is_asked_again() {
        let within = Duration::from_secs(5);
        let first_fails = [
            Said::Hang,
            Said::Answer(Err("the machine did not answer".into())),
            Said::Answer(Err("the machine went away".into())),
            Said::Answer(Err("HTTP 502: Bad Gateway (https://api.github.com/user)".into())),
            Said::Answer(Err("Get \"https://api.github.com/\": dial tcp: lookup api.github.com: no such host".into())),
            frame(Vec::new(), Some("error connecting to api.github.com\ncheck your internet connection or https://githubstatus.com")),
            failing("timeout", "context deadline exceeded"),
            failing("error", "HTTP 503: Service Unavailable"),
            failing("error", "read tcp 10.0.0.2:51234->140.82.112.6:443: read: connection reset by peer"),
            failing("error", "Get \"https://api.github.com/\": EOF"),
            failing("error", "net/http: TLS handshake timeout"),
            failing("error", "HTTP 429: API rate limit exceeded"),
            failing("error", "HTTP 403: API rate limit exceeded for user ID 12951142"),
        ];
        for (n, first) in first_fails.into_iter().enumerate() {
            let (got, asks) = ask_scripted(FAST, within, vec![first, signed_in()]).await;
            assert_eq!(got.as_deref(), Ok("gho_retried1"), "case {n}");
            assert_eq!(asks.len(), 2, "case {n}: asked exactly twice");
        }
        // Twice, then given: the third ask, the last, takes it.
        let (got, asks) = ask_scripted(FAST, within, vec![Said::Hang, failing("error", "HTTP 500"), signed_in()]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 3));
        // What the shipped retry is: three asks, a hung one capped so the
        // next has time, all within the caller's wait.
        assert_eq!(TokenRetry::PROD.backoffs.len() + 1, 3);
        assert!(TokenRetry::PROD.attempt_most * 2 < TOKEN_WAIT);
        assert!(TokenRetry::PROD.backoffs.iter().sum::<Duration>() + TokenRetry::PROD.attempt_least < TOKEN_WAIT - TokenRetry::PROD.attempt_most);
    }

    /// One that keeps failing for a while stops at the most asks, and says
    /// the last reason with no token in it.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_that_keeps_failing_stops_at_the_most_asks_and_names_no_token() {
        let (got, asks) = ask_scripted(FAST, Duration::from_secs(5), (0..5).map(|_| failing("error", "HTTP 503: gho_leakyRetry9 Service Unavailable")).collect()).await;
        let why = got.unwrap_err();
        assert_eq!(asks.len(), 3, "{why}");
        assert!(why.starts_with("gh on the laptop cannot sign in to github.com as octo (error)"), "{why}");
        assert!(!why.contains("gho_leakyRetry9") && why.contains("[redacted]"), "{why}");
        // Hung each time: said as slow, after three asks (the last waited on
        // for all that is left).
        let (got, asks) = ask_scripted(FAST, Duration::from_millis(300), Vec::new()).await;
        assert_eq!((got.unwrap_err().as_str(), asks.len()), ("gh on the laptop timed out while retrieving a token", 3));
        // A transient error naming a token: hidden too.
        let (got, asks) = ask_scripted(FAST, Duration::from_secs(5), (0..3).map(|_| frame(Vec::new(), Some("connection reset by peer; token gho_leakyStderr1"))).collect()).await;
        let why = got.unwrap_err();
        assert_eq!(asks.len(), 3);
        assert!(!why.contains("gho_leakyStderr1"), "{why}");
    }

    /// A node away is asked again after each of the shipped retry's pauses,
    /// and its token taken once it is back; one that stays away is said to
    /// be offline as those end, never waited on for the whole wait.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_of_a_node_away_is_asked_again_and_soon_given_up() {
        let ms = Duration::from_millis;
        let away = || Said::Answer(Err(crate::files::MACHINE_WENT_AWAY.into()));
        let offline = "gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in";
        for (script, taken) in [(vec![away(), signed_in()], ms(250)), (vec![away(), away(), signed_in()], ms(1_000))] {
            let (begun, most) = (tokio::time::Instant::now(), script.len());
            let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, script).await;
            assert_eq!((got.as_deref(), asks.len(), begun.elapsed()), (Ok("gho_retried1"), most, taken));
        }
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, (0..5).map(|_| away()).collect()).await;
        assert_eq!((got.unwrap_err().as_str(), asks.len()), (offline, 1 + TokenRetry::PROD.backoffs.len()));
        assert_eq!(begun.elapsed(), ms(1_000), "the pauses alone");
        // No room for a pause: said at once.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, ms(200), vec![away(), signed_in()]).await;
        assert_eq!((got.unwrap_err().as_str(), asks.len(), begun.elapsed()), (offline, 1, Duration::ZERO));
    }

    /// A refusal is said at once, never asked again: not signed in, another
    /// login, a tool too old, a bad or refused token.
    #[tokio::test(start_paused = true)]
    async fn a_refused_token_ask_is_never_asked_again() {
        let cases = [
            (frame(hosts(json!([])), None), "gh on the laptop is not signed in to github.com"),
            (frame(Vec::new(), None), "gh on the laptop is not signed in to github.com"),
            (frame(hosts(json!([{ "state": "success", "active": true, "login": "mallory", "token": "gho_notMine1" }])), None), "gh on the laptop is signed in to github.com as mallory, not octo"),
            (frame(Vec::new(), Some("unknown flag: --json\nUsage:  gh auth status [flags]")), "gh on the laptop is too old to hand over its sign-in (needs gh 2.81+); update gh or switch this Git account to an app/token sign-in"),
            (failing("error", "HTTP 401: Bad credentials (https://api.github.com/)"), "gh on the laptop cannot sign in to github.com as octo (error): HTTP 401: Bad credentials"),
            (failing("error", "The token in GH_TOKEN is invalid."), "gh on the laptop cannot sign in to github.com as octo (error): The token in GH_TOKEN is invalid."),
            (failing("error", "HTTP 403: Resource not accessible by integration; timed out"), "gh on the laptop cannot sign in to github.com as octo (error): HTTP 403"),
            (Said::Answer(Err("HTTP 401: Bad credentials".into())), "gh on the laptop could not give a token for github.com: HTTP 401: Bad credentials"),
            (Said::Answer(Err("the machine answered something else".into())), "gh on the laptop could not give a token for github.com: the machine answered something else"),
        ];
        for (n, (said, starts)) in cases.into_iter().enumerate() {
            let (got, asks) = ask_scripted(FAST, Duration::from_secs(5), vec![said, signed_in()]).await;
            let why = got.unwrap_err();
            assert_eq!(asks.len(), 1, "case {n}: {why}");
            assert!(why.starts_with(starts), "case {n}: {why}");
            assert!(!why.contains("gho_"), "case {n}: {why}");
        }
    }

    /// The caller's wait holds: no ask starts past it, none after a pause
    /// that leaves too little, and a small wait is all one ask's.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_never_runs_past_its_wait() {
        // Shorter than one ask's cap: one ask, the whole wait its own.
        let slow = TokenRetry { backoffs: &[Duration::from_millis(100), Duration::from_millis(100)], attempt_most: Duration::from_millis(50), attempt_least: Duration::from_millis(1) };
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(slow, Duration::from_millis(30), Vec::new()).await;
        assert_eq!((got.unwrap_err().as_str(), asks.len()), ("gh on the laptop timed out while retrieving a token", 1));
        assert!(begun.elapsed() < Duration::from_millis(30) + Duration::from_millis(100), "{:?}", begun.elapsed());
        // No time at all: one ask, at once.
        let (got, asks) = ask_scripted(FAST, Duration::ZERO, Vec::new()).await;
        assert!(got.is_err() && asks.len() == 1);
        // Room for two capped asks but not a third: each starts in time,
        // the second hedged beside the first.
        let tight = TokenRetry { backoffs: &[Duration::from_millis(5), Duration::from_millis(5)], attempt_most: Duration::from_millis(40), attempt_least: Duration::from_millis(30) };
        let within = Duration::from_millis(100);
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(tight, within, Vec::new()).await;
        assert_eq!(got.unwrap_err(), "gh on the laptop timed out while retrieving a token");
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, Duration::from_millis(45)]);
        assert_eq!(begun.elapsed(), within);
        // The shipped retry within the wait a seeding gives (200 ms): one
        // ask, all of it its own.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, Duration::from_millis(200), Vec::new()).await;
        assert_eq!((got.unwrap_err().as_str(), asks.len()), ("gh on the laptop timed out while retrieving a token", 1));
        assert_eq!(begun.elapsed(), Duration::from_millis(200));
    }

    /// An ask slow past the cap is kept running while another is hedged
    /// beside it after its pause: whichever answers first is taken, and one
    /// that answers during the pause starts no other.
    #[tokio::test(start_paused = true)]
    async fn a_slow_token_ask_is_kept_running_beside_a_hedged_one() {
        let secs = Duration::from_secs;
        let ms = Duration::from_millis;
        // The first answers at 9 s, past the 7 s cap: still taken.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![late(secs(9), signed_in()), Said::Hang]).await;
        assert_eq!(got.as_deref(), Ok("gho_retried1"));
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250)]);
        assert_eq!(begun.elapsed(), secs(9), "taken the moment it answered");
        // The first hangs: the hedged second's answer is taken at once.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![Said::Hang, signed_in()]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 2));
        assert_eq!(begun.elapsed(), ms(7_250), "never waits out the wait");
        // The first answers during the pause: no second ask.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![late(ms(7_100), signed_in()), signed_in()]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 1));
        assert_eq!(begun.elapsed(), ms(7_100));
        // One failing for a while beside one still running: the running one
        // is waited on, and its answer taken.
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![late(secs(8), signed_in()), failing("error", "HTTP 503")]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 2));
        // Out of time with an ask that failed for a while: its reason (the
        // third, after its pause, hung too).
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![Said::Hang, failing("error", "HTTP 503: Service Unavailable")]).await;
        let why = got.unwrap_err();
        assert_eq!(asks.len(), 3);
        assert!(why.starts_with("gh on the laptop cannot sign in to github.com as octo (error): HTTP 503"), "{why}");
    }

    /// The hedged ask failing fast while the first still hangs: the next is
    /// asked after its pause, not held back a whole cap.
    #[tokio::test(start_paused = true)]
    async fn a_hedged_token_ask_failing_fast_is_asked_again_after_its_pause() {
        let ms = Duration::from_millis;
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![Said::Hang, failing("error", "HTTP 503: Service Unavailable"), signed_in()]).await;
        assert_eq!(got.as_deref(), Ok("gho_retried1"));
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250), ms(8_000)]);
        assert_eq!(begun.elapsed(), ms(8_000));
        // An older one failing while the newest still runs: the newest is
        // waited on, never hedged early.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![late(ms(7_500), failing("error", "HTTP 503")), late(ms(2_000), signed_in())]).await;
        assert_eq!(got.as_deref(), Ok("gho_retried1"));
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250)]);
        assert_eq!(begun.elapsed(), ms(9_250));
    }

    /// The newest failing with too little left for its pause beside an
    /// older ask still hung: a longer wait joining makes room, and the ask
    /// owed starts after its pause, not once the hung one gives up.
    #[tokio::test(start_paused = true)]
    async fn an_ask_owed_after_the_newest_failed_starts_once_a_longer_wait_joins() {
        let ms = Duration::from_millis;
        let begun = tokio::time::Instant::now();
        let until = Until::new(begun + TOKEN_WAIT);
        // The first hangs; the second (hedged at 7.25 s) fails at 13.85 s,
        // with 1.15 s left: no room for its 750 ms pause and 500 ms.
        let script = vec![Said::Hang, late(ms(6_600), failing("error", "HTTP 503: Service Unavailable")), signed_in()];
        let joining = async {
            tokio::time::sleep_until(begun + ms(14_000)).await;
            until.raise(begun + ms(14_000) + TOKEN_WAIT);
        };
        let ((got, asks), ()) = tokio::join!(ask_scripted_until(TokenRetry::PROD, &until, script), joining);
        assert_eq!(got.as_deref(), Ok("gho_retried1"));
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250), ms(14_750)]);
        assert_eq!(begun.elapsed(), ms(14_750));
    }

    /// A longer wait joining wakes the asks: a hedge it makes room for
    /// starts at the cap, not when the shorter wait would have ended.
    #[tokio::test(start_paused = true)]
    async fn a_longer_wait_joining_wakes_the_asks_to_hedge_on_time() {
        let ms = Duration::from_millis;
        let begun = tokio::time::Instant::now();
        // 7.5 s: no room for a hedge (7 s, its 250 ms pause and 500 ms).
        let until = Until::new(begun + ms(7_500));
        let started = std::sync::Mutex::new(Vec::new());
        let ask = || {
            started.lock().unwrap().push(tokio::time::Instant::now());
            std::future::pending::<()>()
        };
        let judge = |_: Option<()>| TokenStep::Again("slow".into());
        let joining = async {
            tokio::time::sleep(ms(1_000)).await;
            until.raise(begun);
            assert_eq!(until.get(), begun + ms(7_500), "never moved earlier");
            until.raise(begun + TOKEN_WAIT);
        };
        let (got, ()) = tokio::join!(ask_until(TokenRetry::PROD, &until, ask, judge), joining);
        assert_eq!(got.unwrap_err(), "slow");
        assert_eq!(started.into_inner().unwrap().iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250)]);
        assert_eq!(begun.elapsed(), TOKEN_WAIT);
    }

    /// A hedge is only started when one more ask fits after it: the last
    /// ask has all the time left, never cut at the cap.
    #[tokio::test(start_paused = true)]
    async fn the_last_token_ask_has_all_the_time_left() {
        let ms = Duration::from_millis;
        // Hung throughout: two asks (a third would not fit), the second
        // waited on for all the 7.75 s left.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, Vec::new()).await;
        assert_eq!(got.unwrap_err(), "gh on the laptop timed out while retrieving a token");
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, ms(7_250)]);
        assert_eq!(begun.elapsed(), TOKEN_WAIT);
        // The second answers 7.5 s after it started, past the cap: taken.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, TOKEN_WAIT, vec![Said::Hang, late(ms(7_500), signed_in())]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 2));
        assert_eq!(begun.elapsed(), ms(14_750));
        // A wait with room for the cap but not for a hedge after it: one
        // ask, never cut at 7 s.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(TokenRetry::PROD, ms(7_700), vec![late(ms(7_600), signed_in())]).await;
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 1));
        assert_eq!(begun.elapsed(), ms(7_600));
    }

    /// After its pause, time is read again: with less than the least worth
    /// an ask left (the pause overslept), no ask starts, and the one still
    /// running is waited on to the end.
    #[tokio::test(start_paused = true)]
    async fn no_token_ask_starts_after_a_pause_that_left_too_little() {
        let secs = Duration::from_secs;
        let retry = TokenRetry { backoffs: &[secs(1)], attempt_most: secs(5), attempt_least: secs(2) };
        // As planned: the hedge at 5 s, its pause to 6 s, a second ask.
        let begun = tokio::time::Instant::now();
        let (got, asks) = ask_scripted(retry, secs(10), Vec::new()).await;
        assert!(got.is_err());
        assert_eq!(asks.iter().map(|at| *at - begun).collect::<Vec<_>>(), [Duration::ZERO, secs(6)]);
        // The clock jumps 3 s during the pause: 1.5 s left after it, too
        // little; no second ask, and the first still waited on.
        let begun = tokio::time::Instant::now();
        let oversleep = async {
            tokio::time::sleep(Duration::from_millis(5_500)).await;
            tokio::time::advance(secs(3)).await;
        };
        let ((got, asks), ()) = tokio::join!(ask_scripted(retry, secs(10), vec![late(Duration::from_millis(9_500), signed_in())]), oversleep);
        assert_eq!((got.as_deref(), asks.len()), (Ok("gho_retried1"), 1));
        assert!(begun.elapsed() >= Duration::from_millis(9_500), "{:?}", begun.elapsed());
        // Nothing still running: the last reason, at once.
        let begun = tokio::time::Instant::now();
        let oversleep = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            tokio::time::advance(secs(8)).await;
        };
        let ((got, asks), ()) = tokio::join!(ask_scripted(retry, secs(10), vec![failing("error", "HTTP 503: Service Unavailable"), signed_in()]), oversleep);
        let why = got.unwrap_err();
        assert_eq!(asks.len(), 1, "{why}");
        assert!(why.contains("HTTP 503"), "{why}");
        assert!(begun.elapsed() < secs(10), "{:?}", begun.elapsed());
    }

    #[test]
    fn transient_cli_failures_are_told_from_refusals() {
        for transient in [
            "HTTP 502: Bad Gateway",
            "HTTP 504",
            "HTTP 429: too many requests",
            "dial tcp: lookup api.github.com: no such host",
            "read: connection reset by peer",
            "net/http: TLS handshake timeout",
            "context deadline exceeded (Client.Timeout exceeded while awaiting headers)",
            "Get \"https://api.github.com/\": EOF",
            "unexpected EOF",
            "dial tcp 140.82.112.6:443: i/o timeout",
            "error connecting to api.github.com",
            "net/http: timeout awaiting response headers",
            "http2: server sent GOAWAY and closed the connection; LastStreamID=1999, ErrCode=NO_ERROR",
            "HTTP 408: Request Timeout",
            "the forge answered status 408 Request Timeout",
            // Words saying "invalid" that are no refusal.
            "unexpected EOF: invalid byte in chunk length",
            "read: connection reset by peer (proxy sent an invalid response)",
            "HTTP 503: invalid response from the server while refreshing the token",
            "HTTP 502: invalid response from token endpoint",
            "HTTP 503: invalid JSON in token response",
            "HTTP 500: invalid number of tokens",
            // GitHub's rate limits, which it answers with a 403.
            "HTTP 403: API rate limit exceeded for user ID 12951142. If you reach out to GitHub Support for help, please include the request ID.",
            "HTTP 403: You have exceeded a secondary rate limit",
            "the forge answered status 403 : API rate limit exceeded",
        ] {
            assert!(is_transient_cli_error(transient), "{transient}");
        }
        for permanent in [
            "HTTP 401: Bad credentials",
            "HTTP 403: Forbidden",
            "The token in GH_TOKEN is invalid.",
            "invalid token; connection reset",
            "invalid credentials; HTTP 502",
            "invalid_grant: connection reset by peer",
            "error: invalid_token (HTTP 503)",
            "The token in keyring is invalid. i/o timeout",
            "token is invalid; HTTP 500",
            "invalid authentication; context deadline exceeded",
            "invalid oauth token; connection reset by peer",
            "HTTP 502: invalid access token",
            "error: Invalid refresh token. i/o timeout",
            "invalid or expired token (HTTP 503)",
            "invalid OAuth token: unexpected EOF",
            "invalid or expired access token; HTTP 503",
            "invalid personal access token (HTTP 502)",
            "HTTP 401: Requires authentication; connection reset",
            "HTTP 403: rate limited; HTTP 502",
            // A refusal, whatever it says of the rate limit.
            "HTTP 403: API rate limit exceeded; Bad credentials",
            "HTTP 403: Forbidden; API rate limit exceeded",
            "HTTP 401: API rate limit exceeded",
            "HTTP 403 (https://api.github.com/repos/acme/api-rate-limit-exceeded)",
            "You are not logged into any GitHub hosts. To log in, run: gh auth login",
            "unknown flag: --json",
            "x509: certificate signed by unknown authority",
            "exit status 1",
            "",
            // A host whose name reads like a failure is never one.
            "https://503-demo.invalid/ said nothing",
        ] {
            assert!(!is_transient_cli_error(permanent), "{permanent}");
        }
    }

    /// A bare forge token in what a tool wrote, even one it did not answer
    /// with, is never said back; other words are kept as they are.
    #[test]
    fn bare_forge_tokens_are_never_said_back() {
        let why = hidden("stderr: gho_abcdEFGH1234 ghp_ABCDEFGHijkl5678, token=github_pat_11ABCDEFG0_xyzXYZ123 (glpat-abcdefghij12) ghu_aaaaaaaa1 ghs_bbbbbbbb2 ghr_cccccccc3 gldt-abcdefghij12", &[]);
        assert_eq!(why, "stderr: [redacted] [redacted], token=[redacted] ([redacted]) [redacted] [redacted] [redacted] [redacted]");
        // Each prefix the record knows a forge's token by.
        for prefix in FORGE_TOKEN_PREFIXES {
            assert_eq!(hidden(&format!("denied for {prefix}aB3_dE5-gH7_jK9-mN1p: 401"), &[]), "denied for [redacted]: 401", "{prefix}");
        }
        let kept = "ghost_town gho_short xgho_abcdefghij GH_TOKEN gho_ glpat- gldt- gldt-short github_pat_ my-ghp_ is fine";
        assert_eq!(hidden(kept, &[]), kept);
        // Through what a node said back, failing.
        let mut gh = account(GitSignIn::Cli { node: id("nod_"), program: "gh".into() });
        (gh.forge, gh.host, gh.login, gh.base_url) = (Forge::Github, "github.com".into(), "octo".into(), None);
        let TokenStep::Again(why) = judge_cli_answer(&gh, "the laptop", "gh", Some(Err("HTTP 503 for ghp_leakyBare123456".into()))) else { panic!("transient") };
        assert_eq!(why, "gh on the laptop could not give a token for github.com: HTTP 503 for [redacted]");
    }

    /// A hub with a paired, connected node and `gh` signed in on it, and
    /// what it is sent.
    struct Wired {
        dir: PathBuf,
        outbox: crate::outbox::Outbox,
        keys: Arc<Keys>,
        files: Arc<Files>,
        forges: Arc<Forges>,
        node: NodeId,
        gh: GitAccount,
    }

    impl Wired {
        fn new(name: &str) -> (Wired, tokio::sync::mpsc::Receiver<crate::outbox::Out>) {
            use crate::keys::Kek;
            let dir = std::env::temp_dir().join(format!("pill-git-{name}-{}", crate::keys::random_hex(6).unwrap()));
            std::fs::create_dir_all(&dir).unwrap();
            let keys = Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap());
            let node: NodeId = id("nod_");
            let paired: pill_proto::Node = serde_json::from_value(json!({ "id": node, "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)), "rev": 0, "created_rev": 0 })).unwrap();
            keys.mirror(&[paired], &[]);
            let outbox = crate::outbox::Outbox::default();
            let files = Files::new(outbox.clone(), keys.clone());
            let shapes = crate::forges::load(None).unwrap();
            let forges = Forges::new(files.clone(), Arc::new(Setup::with_forges(shapes.clone())), keys.clone(), shapes, Vec::new());
            let (line, sent) = outbox.line();
            outbox.put(&node, 1, line);
            let mut gh = account(GitSignIn::Cli { node: node.clone(), program: "gh".into() });
            (gh.forge, gh.host, gh.login, gh.base_url) = (Forge::Github, "github.com".into(), "octo".into(), None);
            (Wired { outbox, dir, keys, files, forges, node, gh }, sent)
        }

        fn under_way(&self) -> usize {
            let asks = self.forges.token_asks.lock().unwrap();
            assert!(asks.newest.values().all(|number| asks.under_way.contains_key(number)), "the newest of each is under way");
            asks.under_way.len()
        }
    }

    impl Drop for Wired {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Answers each token ask the node is sent, after `answer_after`
    /// (`None`: never), with its own token (`gho_overTheWire` and its
    /// number): how many it was sent so far.
    fn answering(files: Arc<Files>, node: NodeId, mut sent: tokio::sync::mpsc::Receiver<crate::outbox::Out>, answer_after: Arc<std::sync::Mutex<Option<Duration>>>) -> Arc<std::sync::atomic::AtomicUsize> {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        tokio::spawn(async move {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let order: Value = serde_json::from_str(&text).unwrap();
                if order["frame"] != "forge_call" {
                    continue;
                }
                let n = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                let Some(after) = *answer_after.lock().unwrap() else { continue };
                let (files, node, id) = (files.clone(), node.clone(), order["id"].as_str().unwrap().to_owned());
                tokio::spawn(async move {
                    tokio::time::sleep(after).await;
                    let items = vec![item(json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "login": "octo", "token": format!("gho_overTheWire{n}") }] } }))];
                    files.answered(&node, pill_proto::wire::NodeFrame::Forge(pill_proto::wire::ForgeFrame { id, items, error: None }));
                });
            }
        });
        asked
    }

    /// A machine that restarts under a token ask is not offline: it is asked
    /// again once back, and its token taken.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_cut_by_its_machines_restart_is_asked_again() {
        let (w, mut sent) = Wired::new("cli-restarted");
        let (line, back) = w.outbox.line();
        let restarts = async {
            let Some(crate::outbox::Out::Frame(_)) = sent.recv().await else { panic!("asked") };
            w.outbox.put(&w.node, 2, line);
            w.files.node_restarted(&w.node, 2);
            answering(w.files.clone(), w.node.clone(), back, Arc::new(std::sync::Mutex::new(Some(Duration::from_millis(10)))))
        };
        let (got, asked) = tokio::join!(w.forges.cli_token(&w.gh, "the laptop", TOKEN_WAIT), restarts);
        assert_eq!(got.as_deref(), Ok("gho_overTheWire1"));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "asked once more, of the machine as it came back");
    }

    /// Over the hub's own way to a node: one not connected as it is asked is
    /// asked again once it is, and one that stays away is said to be offline
    /// a second later.
    #[tokio::test(start_paused = true)]
    async fn a_token_ask_of_a_machine_reconnecting_is_asked_again_once_it_is_back() {
        let ms = Duration::from_millis;
        let (w, _sent) = Wired::new("cli-reconnecting");
        w.outbox.drop_node(&w.node, "the hub restarted");
        assert!(!w.files.node_online(&w.node));
        let begun = tokio::time::Instant::now();
        let why = w.forges.cli_token(&w.gh, "the laptop", TOKEN_WAIT).await.unwrap_err();
        assert_eq!(why, "gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in");
        assert_eq!((begun.elapsed(), w.under_way()), (ms(1_000), 0));

        let (line, back) = w.outbox.line();
        let reconnects = async {
            tokio::time::sleep(ms(500)).await;
            w.outbox.put(&w.node, 2, line);
            answering(w.files.clone(), w.node.clone(), back, Arc::new(std::sync::Mutex::new(Some(ms(10)))))
        };
        let begun = tokio::time::Instant::now();
        let (got, asked) = tokio::join!(w.forges.cli_token(&w.gh, "the laptop", TOKEN_WAIT), reconnects);
        assert_eq!((got.as_deref(), begun.elapsed()), (Ok("gho_overTheWire1"), ms(1_010)));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// Callers asking for one account's token at once share one ask of its
    /// node, each within its own wait; nothing is kept once it is done, nor
    /// once no one waits on it.
    #[tokio::test(start_paused = true)]
    async fn token_asks_at_once_share_one_ask_and_none_is_kept() {
        use std::sync::atomic::Ordering::SeqCst;
        let (w, sent) = Wired::new("cli-coalesce");
        let answer_after = Arc::new(std::sync::Mutex::new(Some(Duration::from_secs(1))));
        let asked = answering(w.files.clone(), w.node.clone(), sent, answer_after.clone());
        let ask = |within: Duration| w.forges.cli_token(&w.gh, "the laptop", within);

        // Three at once: one ask, the token for all three.
        let (a, b, c) = tokio::join!(ask(TOKEN_WAIT), ask(TOKEN_WAIT), ask(Duration::from_secs(5)));
        for got in [a, b, c] {
            assert_eq!(got.as_deref(), Ok("gho_overTheWire1"));
        }
        assert_eq!(asked.load(SeqCst), 1, "one ask for three callers");
        assert_eq!(w.under_way(), 0, "nothing kept once done");
        // One after: asked again, never told the last ask's token.
        assert_eq!(ask(TOKEN_WAIT).await.as_deref(), Ok("gho_overTheWire2"));
        assert_eq!(asked.load(SeqCst), 2);

        // A short wait beside a long one: the short one is out of time, and
        // the long one still told when the one ask answers.
        let begun = tokio::time::Instant::now();
        let (short, long) = tokio::join!(
            async {
                let got = ask(Duration::from_millis(200)).await;
                (got, begun.elapsed())
            },
            ask(TOKEN_WAIT)
        );
        assert_eq!(short, (Err("gh on the laptop timed out while retrieving a token".to_owned()), Duration::from_millis(200)));
        assert_eq!(long.as_deref(), Ok("gho_overTheWire3"));
        assert_eq!(asked.load(SeqCst), 3, "one ask for both");
        // The long one first and the short one joining it: the same.
        let (long, short) = tokio::join!(ask(TOKEN_WAIT), ask(Duration::from_millis(200)));
        assert_eq!(long.as_deref(), Ok("gho_overTheWire4"));
        assert_eq!(short.unwrap_err(), "gh on the laptop timed out while retrieving a token");
        assert_eq!(asked.load(SeqCst), 4);

        // The only caller out of time: its ask stopped and forgotten, so the
        // next starts afresh.
        *answer_after.lock().unwrap() = None;
        assert_eq!(ask(Duration::from_millis(200)).await.unwrap_err(), "gh on the laptop timed out while retrieving a token");
        assert_eq!((asked.load(SeqCst), w.under_way()), (5, 0));
        // Dropped before it is told: the same.
        assert!(tokio::time::timeout(Duration::from_millis(100), ask(TOKEN_WAIT)).await.is_err());
        assert_eq!((asked.load(SeqCst), w.under_way()), (6, 0));
        *answer_after.lock().unwrap() = Some(Duration::from_secs(1));
        assert_eq!(ask(TOKEN_WAIT).await.as_deref(), Ok("gho_overTheWire7"));
        assert_eq!((asked.load(SeqCst), w.under_way()), (7, 0));

        // Revoked: said at once, never asked, nothing under way.
        let mut revoked: pill_proto::Node = serde_json::from_value(json!({ "id": w.node, "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)), "rev": 0, "created_rev": 0 })).unwrap();
        revoked.revoked = true;
        w.keys.mirror(&[revoked], &[]);
        let (a, b) = tokio::join!(ask(TOKEN_WAIT), ask(TOKEN_WAIT));
        for got in [a, b] {
            assert!(got.unwrap_err().starts_with("the laptop is revoked"));
        }
        assert_eq!((asked.load(SeqCst), w.under_way()), (7, 0));
    }

    /// A lone caller out of time just as its ask is: told the ask's last
    /// reason, not only that it was slow, and at its own wait's end.
    #[tokio::test(start_paused = true)]
    async fn a_caller_out_of_time_with_its_ask_hears_its_last_reason() {
        let ms = Duration::from_millis;
        let (w, mut sent) = Wired::new("cli-tie");
        let (files, node) = (w.files.clone(), w.node.clone());
        tokio::spawn(async move {
            let mut asks = 0;
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let order: Value = serde_json::from_str(&text).unwrap();
                if order["frame"] != "forge_call" {
                    continue;
                }
                asks += 1;
                if asks == 1 {
                    let id = order["id"].as_str().unwrap().to_owned();
                    files.answered(&node, pill_proto::wire::NodeFrame::Forge(pill_proto::wire::ForgeFrame { id, items: Vec::new(), error: Some("HTTP 503: Service Unavailable".into()) }));
                }
                // The rest left unanswered.
            }
        });
        let retry = TokenRetry { backoffs: &[ms(1)], attempt_most: ms(50), attempt_least: ms(1) };
        let begun = tokio::time::Instant::now();
        let why = w.forges.cli_token_with(retry, &w.gh, "the laptop", ms(200)).await.unwrap_err();
        assert_eq!(why, "gh on the laptop could not give a token for github.com: HTTP 503: Service Unavailable");
        assert_eq!(begun.elapsed(), ms(200));
        assert_eq!(w.under_way(), 0);
    }

    /// A caller arriving while the ask under way may still be answered
    /// joins it; one arriving once it is done asking and its newest ask is
    /// hung past the cap asks afresh, the stale one left to its own caller.
    #[tokio::test(start_paused = true)]
    async fn a_caller_arriving_after_a_stale_token_ask_asks_afresh() {
        use std::sync::atomic::Ordering::SeqCst;
        let ms = Duration::from_millis;
        let (w, sent) = Wired::new("cli-stale");
        let answer_after = Arc::new(std::sync::Mutex::new(None));
        let asked = answering(w.files.clone(), w.node.clone(), sent, answer_after.clone());
        // Two asks at most: the first, hedged at 100 ms by the second.
        let retry = TokenRetry { backoffs: &[ms(1)], attempt_most: ms(100), attempt_least: ms(1) };
        let ask = |within: Duration| w.forges.cli_token_with(retry, &w.gh, "the laptop", within);
        let begun = tokio::time::Instant::now();
        let later = async {
            // At 150 ms both asks are out, the newest 49 ms old: joined.
            tokio::time::sleep(ms(150)).await;
            assert!(tokio::time::timeout(ms(10), ask(Duration::from_secs(2))).await.is_err());
            assert_eq!((asked.load(SeqCst), w.under_way()), (2, 1), "joined, no ask more");
            // At 500 ms its newest is hung past the cap: a fresh ask.
            tokio::time::sleep_until(begun + ms(500)).await;
            *answer_after.lock().unwrap() = Some(ms(10));
            let got = ask(Duration::from_secs(2)).await;
            (got, begun.elapsed(), asked.load(SeqCst))
        };
        let (first, (fresh, at, asks)) = tokio::join!(ask(Duration::from_secs(2)), later);
        assert_eq!((fresh.as_deref(), at, asks), (Ok("gho_overTheWire3"), ms(510), 3));
        assert_eq!(first.unwrap_err(), "gh on the laptop timed out while retrieving a token");
        assert_eq!(begun.elapsed(), Duration::from_secs(2));
        assert_eq!((asked.load(SeqCst), w.under_way()), (3, 0), "the stale one stopped with its last caller");
    }

    /// A caller arriving once its ask is done asking and its newest ask
    /// failed, leaving only asks hung past the cap, asks afresh rather than
    /// joining those.
    #[tokio::test(start_paused = true)]
    async fn a_caller_arriving_after_the_newest_token_ask_failed_asks_afresh() {
        use std::sync::atomic::Ordering::SeqCst;
        let ms = Duration::from_millis;
        let (w, mut sent) = Wired::new("cli-failed-newest");
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (files, node, count) = (w.files.clone(), w.node.clone(), asked.clone());
        tokio::spawn(async move {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let order: Value = serde_json::from_str(&text).unwrap();
                if order["frame"] != "forge_call" {
                    continue;
                }
                let n = count.fetch_add(1, SeqCst) + 1;
                let id = order["id"].as_str().unwrap().to_owned();
                // The first two hang, the third fails at once, the rest
                // answer after 10 ms.
                let (files, node) = (files.clone(), node.clone());
                match n {
                    1 | 2 => {}
                    3 => files.answered(&node, pill_proto::wire::NodeFrame::Forge(pill_proto::wire::ForgeFrame { id, items: Vec::new(), error: Some("HTTP 503: Service Unavailable".into()) })),
                    _ => {
                        tokio::spawn(async move {
                            tokio::time::sleep(ms(10)).await;
                            let items = vec![item(json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "login": "octo", "token": format!("gho_overTheWire{n}") }] } }))];
                            files.answered(&node, pill_proto::wire::NodeFrame::Forge(pill_proto::wire::ForgeFrame { id, items, error: None }));
                        });
                    }
                }
            }
        });
        // Three asks at most: at 0, hedged at 101 ms and at 202 ms.
        let retry = TokenRetry { backoffs: &[ms(1), ms(1)], attempt_most: ms(100), attempt_least: ms(1) };
        let ask = |within: Duration| w.forges.cli_token_with(retry, &w.gh, "the laptop", within);
        let begun = tokio::time::Instant::now();
        let later = async {
            // At 250 ms the newest (48 ms old) has failed: a fresh ask.
            tokio::time::sleep_until(begun + ms(250)).await;
            assert_eq!(asked.load(SeqCst), 3);
            let got = ask(Duration::from_secs(2)).await;
            (got, begun.elapsed(), asked.load(SeqCst))
        };
        let (first, (fresh, at, asks)) = tokio::join!(ask(Duration::from_secs(2)), later);
        assert_eq!((fresh.as_deref(), at, asks), (Ok("gho_overTheWire4"), ms(260), 4));
        assert_eq!(first.unwrap_err(), "gh on the laptop could not give a token for github.com: HTTP 503: Service Unavailable");
        assert_eq!(begun.elapsed(), Duration::from_secs(2));
        assert_eq!((asked.load(SeqCst), w.under_way()), (4, 0));
    }

    /// Through the hub's own way to a node: a node that never answers the
    /// first ask is asked again, and its second answer's token taken.
    #[tokio::test(start_paused = true)]
    async fn a_cli_token_ask_a_node_left_unanswered_is_asked_again_over_the_wire() {
        use crate::keys::{Kek, Keys};
        let dir = std::env::temp_dir().join(format!("pill-git-cli-retry-{}", crate::keys::random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), Kek::random().unwrap()).unwrap());
        let node: NodeId = id("nod_");
        let paired: pill_proto::Node = serde_json::from_value(json!({ "id": node, "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)), "rev": 0, "created_rev": 0 })).unwrap();
        keys.mirror(&[paired], &[]);
        let outbox = crate::outbox::Outbox::default();
        let files = Files::new(outbox.clone(), keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let forges = Forges::new(files.clone(), Arc::new(Setup::with_forges(shapes.clone())), keys, shapes, Vec::new());
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let answering = {
            let (files, node) = (files.clone(), node.clone());
            tokio::spawn(async move {
                let mut asks = 0;
                while let Some(out) = sent.recv().await {
                    let crate::outbox::Out::Frame(text) = out else { continue };
                    let order: Value = serde_json::from_str(&text).unwrap();
                    if order["frame"] != "forge_call" {
                        continue;
                    }
                    asks += 1;
                    if asks == 1 {
                        continue; // Left unanswered.
                    }
                    let items = vec![item(json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "login": "octo", "token": "gho_overTheWire1" }] } }))];
                    files.answered(&node, pill_proto::wire::NodeFrame::Forge(pill_proto::wire::ForgeFrame { id: order["id"].as_str().unwrap().to_owned(), items, error: None }));
                    return asks;
                }
                asks
            })
        };
        let mut gh = account(GitSignIn::Cli { node: node.clone(), program: "gh".into() });
        (gh.forge, gh.host, gh.login, gh.base_url) = (Forge::Github, "github.com".into(), "octo".into(), None);
        let retry = TokenRetry { backoffs: &[Duration::from_millis(1), Duration::from_millis(1)], attempt_most: Duration::from_millis(100), attempt_least: Duration::from_millis(1) };
        let got = forges.cli_token_with(retry, &gh, "the laptop", Duration::from_secs(5)).await;
        assert_eq!(got.as_deref(), Ok("gho_overTheWire1"));
        assert_eq!(tokio::time::timeout(Duration::from_secs(5), answering).await.unwrap().unwrap(), 2, "asked exactly twice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shipped_shapes_name_an_api_for_app_sign_ins() {
        let shapes = crate::forges::load(None).unwrap();
        for shape in &shapes {
            let api = shape.api.as_ref().unwrap_or_else(|| panic!("{} has no API shape", shape.forge));
            assert!(api.auth.contains("{token}") && api.calls.contains_key("user") && api.calls.contains_key("pr"), "{}", shape.forge);
        }
        let github = shapes.iter().find(|shape| shape.forge == "github").unwrap();
        let mut account = account(GitSignIn::App { secret_ref: "k".into(), how: Default::default() });
        (account.host, account.base_url) = ("github.com".into(), None);
        assert_eq!(Forges::base(github.api.as_ref().unwrap(), &account), "https://api.github.com");
        (account.host, account.base_url) = ("git.corp.invalid".into(), Some("https://git.corp.invalid".into()));
        assert_eq!(Forges::base(github.api.as_ref().unwrap(), &account), "https://git.corp.invalid/api/v3");
    }
}
