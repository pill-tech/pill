//! Web deploys, first class (NI-W1): a deploy an agent runs with
//! `integration_exec` on Vercel, Cloudflare, Netlify, Railway or Fly.io is
//! kept as a release deliverable (`application/vnd.pill.release+json`,
//! `kind: "web_deploy"`), each deploy, promotion and rollback its next
//! revision; a preview goes to Production only on the owner's yes in Inbox;
//! and Production rolls back to its previous healthy deploy in one tap.
//!
//! - **Recorded by itself** ([`after_exec`]): a deploy, promote or
//!   rollback call ([`classify`], read as the tier check reads a call:
//!   flags and their values skipped; never `list`, `logs`, `whoami` or
//!   `status`) is read from what the CLI printed ([`parse`]: its JSON
//!   first, then each provider's own lines), held to safe bounded words
//!   (an `https://` address with no credentials and no loopback, private or
//!   metadata host; ids, branches and commits of plain characters), and
//!   committed over the deliverable's head, which carries the last healthy
//!   Production deploy forward ([`snapshot`]). Nothing that follows ever
//!   fails the run: what could not be kept is said back as a warning.
//! - **Promotion, gated** ([`promote_ask`], [`listen`]): the owner's
//!   `integration.web_deploy_promote_ask` raises the hub's own pre-flight
//!   ask (`category: deploy`, `outward_kind: deploy`) pinning the release,
//!   one open per deliverable and deploy. Only that ask's yes (raised by
//!   the hub, never a thread's own ask) runs the provider's promotion
//!   ([`plan_promote_argv`]) on the profile's machine, commits the
//!   Production revision and settles the outward action the yes recorded.
//!   Vercel builds a preview again for Production and says so at once, so
//!   its promotion is `building` until `vercel inspect --wait` has seen the
//!   new deploy end ([`follow_build`]): never `ready` for a build begun.
//! - **Rollback, one tap** ([`rollback`]): the owner's
//!   `integration.web_deploy_rollback` runs [`plan_rollback_argv`] against
//!   the previous healthy deploy, records the outward action and commits a
//!   `rolled_back` revision.
//! - **Dark until offered** ([`FEATURE`]): a hub that does not say the
//!   feature in its welcome keeps no deploy, refuses both commands and runs
//!   no yes. What such a hub finds left open is still settled ([`sweep`]).
//! - **Words, never flags**: every word the hub puts on a command line
//!   comes from a snapshot it validated, and is refused when it starts with
//!   `-` or holds anything but its own plain characters.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use pill_proto::integrations_exec::{runs_subcommand, IntegrationOp, IntegrationResult, IntegrationRunOutput, DEFAULT_PROFILE, EXEC_OUTPUT_DEFAULT, WEB_DEPLOY_PROMOTE_ASK_COMMAND, WEB_DEPLOY_ROLLBACK_COMMAND};
use pill_proto::{
    Actor, AnswerValue, Applied, Ask, AskId, AskState, CapabilityTier, Command, Deliverable, DeliverableId, DeliverableRevision, DeliverableRevisionId, DeliverableSource, IntegrationProfileRow, MemberId, Millis, OutwardActionId, OutwardActionStatus, Output,
    PartSpec, PreflightKind, Rejected, RevisionState, Thread, ThreadId,
};
use serde_json::{json, Map, Value};

use super::{kind, oauth_pkce, owner_only, pair_node, plan_profile, plan_run_for_tier, Entry, Planned, ANSWER_GRACE};
use crate::files::IntegrationCallError;
use crate::way_in::WayIn;

/// The product feature web deploys wait for (`pill_proto::features`).
pub const FEATURE: &str = "web_deploy_release";
/// Why a hub that does not offer [`FEATURE`] refuses its commands.
pub const NOT_OFFERED: &str = "web deploy release cards are not turned on in this hub";
/// The media type a web deploy is kept as: the release card's, as AppDrop's.
pub const RELEASE_MEDIA_TYPE: &str = super::appdrop::RELEASE_MEDIA_TYPE;
/// The integrations whose deploys are kept, each with its name.
pub const PROVIDERS: [(&str, &str); 5] = [("vercel", "Vercel"), ("cloudflare", "Cloudflare"), ("netlify", "Netlify"), ("railway", "Railway"), ("flyctl", "Fly.io")];
/// The id of the pre-flight part the hub's promotion ask carries.
pub const PROMOTE_PART: &str = "promote";
/// The title of the hub's promotion ask.
pub const PROMOTE_TITLE: &str = "Promote preview to Production";
/// The promotion ask's fact naming the Production deploy that stood when
/// it was raised: a yes given after Production moved on is not run.
pub const CURRENT_PROD: &str = "Current Prod";
/// The most warnings a snapshot keeps, and the longest.
pub const WARNINGS_MOST: usize = 8;
pub const WARNING_MOST: usize = 300;
/// The longest address a snapshot keeps.
pub const URL_MOST: usize = 2048;
/// The longest name a snapshot keeps.
const NAME_MOST: usize = 100;
/// The longest deploy id, site, project, service or image a snapshot keeps.
const ID_MOST: usize = 128;
const IMAGE_MOST: usize = 256;
/// The longest branch a snapshot keeps.
const BRANCH_MOST: usize = 200;
/// How long a promotion or rollback may run on its machine.
const RUN_MS: u64 = 10 * 60 * 1000;

/// Whether `integration` is one whose deploys are kept.
pub fn is_provider(integration: &str) -> bool {
    PROVIDERS.iter().any(|(id, _)| *id == integration)
}

/// A provider's name in words (`Fly.io`), for one whose deploys are kept.
pub fn provider_name(integration: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|(id, _)| *id == integration).map(|(_, name)| *name)
}

// ------------------------------------------------------------------ words

/// Where a deploy stands: Production, a preview, or staging.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Env {
    Production,
    Preview,
    Staging,
}

impl Env {
    pub fn as_str(self) -> &'static str {
        match self {
            Env::Production => "production",
            Env::Preview => "preview",
            Env::Staging => "staging",
        }
    }

    fn of(word: &str) -> Option<Env> {
        match word {
            "production" => Some(Env::Production),
            "preview" => Some(Env::Preview),
            "staging" => Some(Env::Staging),
            _ => None,
        }
    }

    /// An environment as a CLI names it: `production` (or `prod`), else
    /// `staging`, else any other is a preview.
    fn named(word: &str) -> Env {
        match word.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => Env::Production,
            "staging" | "stage" => Env::Staging,
            _ => Env::Preview,
        }
    }
}

/// The statuses a snapshot says.
pub const STATUSES: [&str; 6] = ["ready", "building", "queued", "failed", "canceled", "rolled_back"];

/// A provider's word for where a deploy stands, as a snapshot says it.
fn status_of(word: &str) -> Option<&'static str> {
    match word.trim().to_ascii_lowercase().as_str() {
        "ready" | "success" | "succeeded" | "deployed" | "active" | "live" | "published" | "complete" | "completed" => Some("ready"),
        "building" | "uploading" | "uploaded" | "processing" | "prepared" | "preparing" | "deploying" | "initializing" | "pending" | "in_progress" | "running" => Some("building"),
        "queued" | "new" | "enqueued" | "waiting" => Some("queued"),
        "error" | "failed" | "failure" | "crashed" | "rejected" | "blocked" => Some("failed"),
        "canceled" | "cancelled" | "removed" | "skipped" => Some("canceled"),
        _ => None,
    }
}

// ------------------------------------------------------------------ calls

/// What a call does to a deploy, as the hub follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// A new deploy, to this environment.
    Deploy(Env),
    /// A deploy put on Production.
    Promote,
    /// Production put back on an earlier deploy.
    Rollback,
    /// A given deploy published to Production (Netlify's
    /// `restoreSiteDeploy`): a rollback when it is the previous healthy
    /// one, else a promotion.
    Restore,
}

/// Whether `argv` names any of `names` (`--prod`, `--target=production`).
fn has_flag(argv: &[String], names: &[&str]) -> bool {
    argv.iter().any(|w| names.iter().any(|n| w == n || w.strip_prefix(n).is_some_and(|rest| rest.starts_with('='))))
}

/// Whether `argv` turns the switch `name` on (`--dry-run`,
/// `--dry-run=true`), never where it says `=false`.
fn switched_on(argv: &[String], name: &str) -> bool {
    argv.iter().any(|w| w == name || w.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')).is_some_and(|value| value != "false"))
}

/// The value `argv` gives the first of `names`: `--name value` or
/// `--name=value`, never a word that is itself a flag.
fn flag_value<'a>(argv: &'a [String], names: &[&str]) -> Option<&'a str> {
    for (at, word) in argv.iter().enumerate() {
        for name in names {
            if word == name {
                return argv.get(at + 1).map(String::as_str).filter(|v| !v.starts_with('-') && !v.is_empty());
            }
            if let Some(value) = word.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
                return Some(value).filter(|v| !v.is_empty());
            }
        }
    }
    None
}

/// The words of `argv` that are neither a flag nor the value of one of
/// `value_flags` (written apart).
fn plain_words<'a>(argv: &'a [String], value_flags: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut skip = false;
    for word in argv {
        if skip {
            skip = false;
            continue;
        }
        if word.starts_with('-') {
            skip = value_flags.contains(&word.as_str());
            continue;
        }
        out.push(word.as_str());
    }
    out
}

/// Vercel's flags that take the next word as their value.
const VERCEL_VALUE_FLAGS: [&str; 16] = ["--scope", "-S", "--team", "-T", "--cwd", "--local-config", "-A", "--target", "--env", "-e", "--build-env", "-b", "--meta", "-m", "--regions", "--archive"];
/// Words that only ask a CLI about itself.
const HELP_FLAGS: [&str; 4] = ["--help", "-h", "--version", "-v"];

/// The call `argv` is to `integration`, when it is one the hub follows: a
/// deploy, a promotion or a rollback, read as the tier check reads a call
/// ([`runs_subcommand`]). Never a listing, a log, a status or a sign-in,
/// nor a call that only shows what it would do or runs on the machine alone
/// (`--dry-run`; Cloudflare's `--local`): nothing was deployed.
pub fn classify(integration: &str, argv: &[String]) -> Option<Call> {
    let runs = |prefix: &[&str]| runs_subcommand(argv, prefix);
    if has_flag(argv, &HELP_FLAGS) || argv.iter().any(|w| w == "help") {
        return None;
    }
    if switched_on(argv, "--dry-run") || (integration == "cloudflare" && switched_on(argv, "--local")) {
        return None;
    }
    match integration {
        "vercel" => {
            if runs(&["promote", "status"]) || runs(&["rollback", "status"]) {
                return None;
            }
            if runs(&["promote"]) {
                return Some(Call::Promote);
            }
            if runs(&["rollback"]) {
                return Some(Call::Rollback);
            }
            // `vercel` alone (its flags aside) deploys the folder, as
            // `vercel deploy` does.
            if runs(&["deploy"]) || runs(&["redeploy"]) || plain_words(argv, &VERCEL_VALUE_FLAGS).is_empty() {
                let env = if has_flag(argv, &["--prod", "--production"]) { Env::Production } else { flag_value(argv, &["--target"]).map_or(Env::Preview, Env::named) };
                return Some(Call::Deploy(env));
            }
            None
        }
        "netlify" => {
            if runs(&["deploy"]) {
                let prod = has_flag(argv, &["--prod", "-p", "--prod-if-unlocked", "--prodIfUnlocked"]);
                return Some(Call::Deploy(if prod { Env::Production } else { Env::Preview }));
            }
            if runs(&["api", "restoreSiteDeploy"]) {
                return Some(Call::Restore);
            }
            if runs(&["api", "rollbackSiteDeploy"]) {
                return Some(Call::Rollback);
            }
            None
        }
        "cloudflare" => {
            if runs(&["workers", "versions", "upload"]) {
                return Some(Call::Deploy(Env::Preview));
            }
            if runs(&["workers", "deployments", "create"]) {
                return Some(Call::Promote);
            }
            if runs(&["workers", "rollback"]) || runs(&["pages", "deployments", "rollback"]) {
                return Some(Call::Rollback);
            }
            if runs(&["pages", "deploy"]) || runs(&["pages", "deployments", "create"]) {
                let env = match flag_value(argv, &["--branch"]) {
                    Some(branch) if !matches!(branch, "main" | "master" | "production") => Env::Preview,
                    _ => Env::Production,
                };
                return Some(Call::Deploy(env));
            }
            if runs(&["deploy"]) || runs(&["workers", "deploy"]) {
                return Some(Call::Deploy(Env::Production));
            }
            None
        }
        "railway" => {
            if runs(&["up"]) || runs(&["redeploy"]) {
                let env = flag_value(argv, &["--environment", "-e"]).map_or(Env::Production, Env::named);
                return Some(Call::Deploy(env));
            }
            None
        }
        "flyctl" => {
            if runs(&["deploy"]) {
                return Some(Call::Deploy(Env::Production));
            }
            None
        }
        _ => None,
    }
}

// --------------------------------------------------------------- validators

/// `text` on one line of at most `most` characters: no control character,
/// no mid-dot, spaces folded. None when nothing is left.
pub fn one_line(text: &str, most: usize) -> Option<String> {
    let line: String = text.chars().filter(|c| !pill_proto::outward::is_format(*c)).map(|c| if c.is_control() || c == '\u{b7}' || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    Some(if line.chars().count() > most { line.chars().take(most.saturating_sub(1)).collect::<String>() + "…" } else { line })
}

/// An id as a deploy, version, site, project or service goes by: 1 to
/// [`ID_MOST`] letters, digits, `.`, `_`, `:` and `-`, starting with a
/// letter or digit (so never read as a flag).
pub fn safe_id(text: &str) -> Option<String> {
    let text = text.trim();
    let ok = !text.is_empty() && text.len() <= ID_MOST && text.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'));
    ok.then(|| text.to_owned())
}

/// A branch: letters, digits, `.`, `_`, `/` and `-`, never `..` nor a
/// leading `-`, at most [`BRANCH_MOST`].
pub fn safe_branch(text: &str) -> Option<String> {
    let text = text.trim();
    let ok = !text.is_empty()
        && text.len() <= BRANCH_MOST
        && !text.starts_with('-')
        && !text.starts_with('/')
        && !text.contains("..")
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'));
    ok.then(|| text.to_owned())
}

/// A commit: 7 to 40 hex digits, lowercased.
pub fn safe_commit(text: &str) -> Option<String> {
    let text = text.trim();
    ((7..=40).contains(&text.len()) && text.chars().all(|c| c.is_ascii_hexdigit())).then(|| text.to_ascii_lowercase())
}

/// A container image a Fly.io app runs (`registry.fly.io/app:deployment-…`).
fn safe_image(text: &str) -> Option<String> {
    let text = text.trim();
    let ok = !text.is_empty() && text.len() <= IMAGE_MOST && text.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-' | '/' | '@'));
    ok.then(|| text.to_owned())
}

/// A host a card may link to: a DNS name of letters, digits, `-` and `.`,
/// with at least one dot, never an IP literal, `localhost`, a `.local`,
/// `.localhost` or `.internal` name, nor a cloud's metadata name.
pub fn safe_host(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return None;
    }
    if !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') || host.starts_with('-') || host.starts_with('.') || host.contains("..") {
        return None;
    }
    // Any IP literal (dotted digits, hex or octal forms alike) is refused:
    // a deploy's address is a name.
    let last = host.rsplit('.').next().unwrap_or_default();
    if last.chars().all(|c| c.is_ascii_digit()) || host.split('.').any(|label| label.strip_prefix("0x").is_some_and(|hex| !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()))) {
        return None;
    }
    for refused in ["localhost", "local", "internal", "localdomain", "home.arpa", "in-addr.arpa", "ip6.arpa"] {
        if host == refused || host.ends_with(&format!(".{refused}")) {
            return None;
        }
    }
    if host == "metadata.google.internal" || host.starts_with("metadata.") || host == "instance-data" {
        return None;
    }
    Some(host)
}

/// An `https://` address a card may link to: at most [`URL_MOST`], no
/// space or control character, no credentials, a [`safe_host`], a port of
/// digits at most. Its scheme and host lowercased, the rest as it was.
pub fn safe_url(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() > URL_MOST || text.chars().any(|c| c.is_control() || c.is_whitespace() || pill_proto::outward::is_format(c) || matches!(c, '\\' | '"' | '<' | '>' | '`')) {
        return None;
    }
    let rest = text.get(..8).filter(|head| head.eq_ignore_ascii_case("https://")).map(|_| &text[8..])?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') || authority.starts_with('[') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0) => (host, Some(port)),
        Some(_) => return None,
        None => (authority, None),
    };
    let host = safe_host(host)?;
    Some(match port {
        Some(port) => format!("https://{host}:{port}{tail}"),
        None => format!("https://{host}{tail}"),
    })
}

/// The host of a [`safe_url`].
fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#', ':']).unwrap_or(rest.len());
    Some(rest[..end].to_owned())
}

/// A name as a card says it.
fn safe_name(text: &str) -> Option<String> {
    one_line(text, NAME_MOST)
}

// ------------------------------------------------------------ reading output

/// What a deploy's output said of it, each part checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub deploy_id: Option<String>,
    pub url: Option<String>,
    pub name: Option<String>,
    pub target_domain: Option<String>,
    pub status: Option<&'static str>,
    pub environment: Option<Env>,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub build_duration_ms: Option<u64>,
    pub target_kind: Option<&'static str>,
    pub site_id: Option<String>,
    pub project_id: Option<String>,
    pub service_name: Option<String>,
    pub image_ref: Option<String>,
    /// The Vercel team the deploy ran under (`--scope`, or its Inspect
    /// link): provenance, never a route.
    pub team_slug: Option<String>,
    /// The provider's own page of the deploy (Vercel's Inspect link): its
    /// address until it has one of its own.
    pub inspect_url: Option<String>,
    /// What a Vercel promotion or rollback that ended with 0 came to.
    pub vercel: Option<VercelSaid>,
    pub warnings: Vec<String>,
}

/// The first object of what a CLI printed as JSON: itself, the first of an
/// array, or the first of a `data`/`result` list.
fn json_object(stdout: &str) -> Option<Map<String, Value>> {
    let text = stdout.trim();
    if !(text.starts_with('{') || text.starts_with('[')) {
        return None;
    }
    let value: Value = serde_json::from_str(text).ok()?;
    match &value {
        Value::Object(map) => match map.get("data").or_else(|| map.get("result")) {
            Some(Value::Object(inner)) => Some(inner.clone()),
            Some(Value::Array(items)) => items.iter().find_map(Value::as_object).cloned(),
            _ => Some(map.clone()),
        },
        Value::Array(items) => items.iter().find_map(Value::as_object).cloned(),
        _ => None,
    }
}

fn text_in<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| map.get(*k).and_then(Value::as_str)).filter(|t| !t.trim().is_empty())
}

/// An address a JSON field gives: `https://…`, or a bare host Vercel's API
/// gives (`app-x.vercel.app`) made one.
fn url_in(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| {
        let raw = map.get(*k)?.as_str()?.trim();
        if raw.contains("://") {
            safe_url(raw)
        } else {
            safe_url(&format!("https://{raw}"))
        }
    })
}

/// Each `https://` address in `text`, in order, trailing punctuation cut.
fn urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("https://").map(|i| i + from) {
        let end = text[at..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '`' | ',')).map_or(text.len(), |i| i + at);
        let raw = text[at..end].trim_end_matches(['.', ';', ':', '!']);
        if let Some(url) = safe_url(raw) {
            out.push(url);
        }
        from = end.max(at + 8);
    }
    out
}

/// The address after `label` on one of `text`'s lines (`Production: https://…`).
fn labelled_url(text: &str, labels: &[&str]) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.trim();
        labels.iter().find_map(|label| {
            let at = line.find(label)?;
            urls(&line[at + label.len()..]).into_iter().next()
        })
    })
}

/// The word after `label` on one of `text`'s lines (`Version ID: 4f2…`).
fn labelled_word<'a>(text: &'a str, labels: &[&str]) -> Option<&'a str> {
    text.lines().find_map(|line| labels.iter().find_map(|label| line.find(label).and_then(|at| line[at + label.len()..].split_whitespace().next())))
}

/// Whether an address is a provider's own dashboard, never a deploy's.
fn dashboard(url: &str) -> bool {
    let Some(host) = host_of(url) else { return true };
    matches!(host.as_str(), "vercel.com" | "app.netlify.com" | "dash.cloudflare.com" | "railway.com" | "railway.app" | "fly.io" | "www.fly.io" | "api.netlify.com" | "api.vercel.com" | "docs.netlify.com" | "vercel.link" | "ntl.fyi")
}

/// The last `[12s]`, `[850ms]` or `[1m]` timing a CLI printed, in ms.
fn timing(text: &str) -> Option<u64> {
    let mut found = None;
    let mut from = 0;
    while let Some(at) = text[from..].find('[').map(|i| i + from) {
        let Some(end) = text[at..].find(']').map(|i| i + at) else { break };
        let inner = &text[at + 1..end];
        let digits: String = inner.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u64>() {
            match &inner[digits.len()..] {
                "ms" => found = Some(n),
                "s" => found = Some(n.saturating_mul(1_000)),
                "m" => found = Some(n.saturating_mul(60_000)),
                _ => {}
            }
        }
        from = end + 1;
    }
    found
}

/// The warnings a CLI printed (`Warning: …`, `WARN …`), redacted, a line
/// each, at most [`WARNINGS_MOST`].
fn warnings_of(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let trimmed = line.trim().trim_start_matches(['▲', '⚠', '!', ' ']);
            let lower = trimmed.to_ascii_lowercase();
            let rest = ["warning:", "warn:", "warn "].iter().find_map(|head| lower.starts_with(head).then(|| &trimmed[head.len()..]))?;
            one_line(&super::appdrop::redact(rest, None), WARNING_MOST)
        })
        .take(WARNINGS_MOST)
        .collect()
}

/// What Vercel's `promote` or `rollback` says it did, read from its words:
/// it ends with 0 for each of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VercelSaid {
    /// Production serves the deploy named.
    Done,
    /// A preview has no Production build to serve: a new one has begun.
    Building,
    /// Nothing was changed.
    Skipped,
    /// Taken, queued or rolling out: Production is not said to serve it.
    Unsettled,
}

/// [`VercelSaid`] of what a `promote` or `rollback` that ended with 0
/// printed (`vercel` 69: `Success! web was promoted to …`, `Successfully
/// created new deployment of web at …`, `Promote deployment was skipped`,
/// or its `--json`'s `outcome`). Anything else is unsettled: a promotion
/// is never taken for done by its exit code alone.
fn vercel_said(stdout: &str, both: &str) -> VercelSaid {
    let outcome = json_object(stdout).and_then(|map| text_in(&map, &["outcome"]).map(str::to_owned));
    if both.contains("created new deployment of") {
        VercelSaid::Building
    } else if both.contains(" was promoted to ") || both.contains(" was rolled back to ") || matches!(outcome.as_deref(), Some("promoted" | "rolled_back")) {
        VercelSaid::Done
    } else if both.contains("Promote deployment was skipped") || both.contains("Rollback was skipped") || outcome.as_deref() == Some("unchanged") {
        VercelSaid::Skipped
    } else {
        VercelSaid::Unsettled
    }
}

/// A Vercel deploy's id as its API and CLI take it: its Inspect link and
/// people leave out the `dpl_`.
fn vercel_id(text: &str) -> Option<String> {
    let id = safe_id(text)?;
    Some(if id.starts_with("dpl_") { id } else { format!("dpl_{id}") })
}

/// `https://vercel.com/<team>/<project>/<id>`: its team, project and id.
/// None for any other address, Vercel's docs among them.
fn vercel_page(url: &str) -> Option<(String, String, String)> {
    let path = url.strip_prefix("https://vercel.com/").or_else(|| url.strip_prefix("https://www.vercel.com/"))?;
    let mut parts = path.split(['?', '#']).next()?.split('/').filter(|part| !part.is_empty());
    let (team, project, id) = (parts.next()?, parts.next()?, parts.next()?);
    if matches!(team, "docs" | "help" | "kb" | "blog" | "guides" | "changelog" | "api") {
        return None;
    }
    Some((safe_id(team)?, safe_name(project)?, vercel_id(id)?))
}

/// What `integration`'s output says of the deploy a `call` made: its JSON
/// first (`--json`), then each provider's own lines. `ok`: the run ended
/// with 0.
pub fn parse(integration: &str, call: Call, argv: &[String], stdout: &str, stderr: &str, ok: bool) -> Parsed {
    let mut p = Parsed::default();
    let both = format!("{stdout}\n{stderr}");
    let call_env = match call {
        Call::Deploy(env) => env,
        Call::Promote | Call::Rollback | Call::Restore => Env::Production,
    };
    if let Some(map) = json_object(stdout) {
        let meta = map.get("meta").and_then(Value::as_object);
        let env = text_in(&map, &["target", "context", "environment"]).map(Env::named).or(Some(call_env));
        p.environment = env;
        p.deploy_id = text_in(&map, &["deploy_id", "deployId", "deploymentId", "deployment_id", "version_id", "versionId", "id", "uid"]).and_then(safe_id);
        let live = url_in(&map, &["ssl_url", "url", "alias_url", "aliasUrl"]);
        let deploy = url_in(&map, &["deploy_ssl_url", "deploy_url", "deploymentUrl", "deployment_url", "preview_url", "previewUrl"]);
        p.url = if env == Some(Env::Production) { live.clone().or(deploy) } else { deploy.or(live.clone()) };
        if env == Some(Env::Production) {
            p.target_domain = live.as_deref().and_then(host_of);
        }
        p.name = text_in(&map, &["site_name", "name", "projectName", "project_name", "app", "app_name", "service", "script", "script_name"]).and_then(safe_name);
        p.site_id = text_in(&map, &["site_id", "siteId"]).and_then(safe_id);
        p.project_id = text_in(&map, &["project_id", "projectId"]).and_then(safe_id);
        p.status = text_in(&map, &["state", "readyState", "status"]).and_then(status_of);
        p.branch = text_in(&map, &["branch", "gitBranch"]).or_else(|| meta.and_then(|m| text_in(m, &["githubCommitRef", "gitlabCommitRef", "bitbucketCommitRef", "branch"]))).and_then(safe_branch);
        p.commit = text_in(&map, &["commit_ref", "commit", "commitSha", "commit_sha", "sha"]).or_else(|| meta.and_then(|m| text_in(m, &["githubCommitSha", "gitlabCommitSha", "bitbucketCommitSha", "commit"]))).and_then(safe_commit);
        p.build_duration_ms = map
            .get("build_duration_ms")
            .or_else(|| map.get("buildDurationMs"))
            .and_then(Value::as_u64)
            .or_else(|| map.get("deploy_time").and_then(Value::as_u64).map(|s| s.saturating_mul(1_000)));
    }
    match integration {
        "vercel" => {
            // The new deploy's own line first, then any page of a deploy.
            let page = labelled_url(&both, &["created new deployment of", "Inspect:"]).filter(|u| vercel_page(u).is_some()).or_else(|| urls(&both).into_iter().find(|u| vercel_page(u).is_some()));
            if let Some((team, project, id)) = page.as_deref().and_then(vercel_page) {
                p.team_slug = Some(team);
                p.name = p.name.take().or(Some(project));
                p.deploy_id = p.deploy_id.take().or(Some(id));
                p.inspect_url = page;
            }
            // What Vercel printed is the project's own team; the caller's flag
            // may be another word for it, and would split one project in two.
            if p.team_slug.is_none() {
                p.team_slug = flag_value(argv, &["--scope", "-S", "--team", "-T"]).and_then(safe_id);
            }
            if ok && matches!(call, Call::Promote | Call::Rollback) {
                p.vercel = Some(vercel_said(stdout, &both));
            }
            // `--no-wait` ends as the build begins.
            if ok && p.status.is_none() && (p.vercel == Some(VercelSaid::Building) || has_flag(argv, &["--no-wait"])) {
                p.status = Some("building");
            }
            let prod = labelled_url(&both, &["Production:"]);
            let preview = labelled_url(&both, &["Preview:"]);
            if prod.is_some() {
                p.environment = Some(Env::Production);
            }
            if p.url.is_none() {
                p.url = prod.clone().or(preview).or_else(|| urls(stdout).into_iter().rev().find(|u| !dashboard(u))).or_else(|| urls(stderr).into_iter().find(|u| !dashboard(u)));
            }
            if p.target_domain.is_none() {
                p.target_domain = labelled_url(&both, &["Aliased:"]).as_deref().and_then(host_of);
            }
            p.build_duration_ms = p.build_duration_ms.or_else(|| timing(&both));
        }
        "netlify" => {
            for url in urls(&both) {
                if host_of(&url).as_deref() == Some("app.netlify.com") {
                    let parts: Vec<&str> = url.trim_start_matches("https://app.netlify.com/").split(['/', '?', '#']).collect();
                    if matches!(parts.first(), Some(&("sites" | "projects"))) && parts.get(2) == Some(&"deploys") {
                        p.name = p.name.take().or_else(|| parts.get(1).and_then(|n| safe_name(n)));
                        p.deploy_id = p.deploy_id.take().or_else(|| parts.get(3).and_then(|id| safe_id(id)));
                    }
                }
            }
            let draft = labelled_url(&both, &["Website draft URL:", "Draft URL:", "Unique deploy URL:", "Unique Deploy URL:", "Deploy URL:"]);
            let live = labelled_url(&both, &["Website URL:", "Production URL:", "Site URL:"]);
            if p.url.is_none() {
                p.url = if call_env == Env::Production { live.clone().or(draft.clone()) } else { draft.clone().or(live.clone()) };
            }
            if call_env == Env::Production && p.target_domain.is_none() {
                p.target_domain = live.as_deref().and_then(host_of);
            }
            // `https://<24 hex>--<site>.netlify.app`: the deploy and its site.
            if let Some(host) = draft.as_deref().and_then(host_of) {
                if let Some((id, rest)) = host.split_once("--") {
                    p.deploy_id = p.deploy_id.take().or_else(|| safe_id(id));
                    p.name = p.name.take().or_else(|| rest.split('.').next().and_then(safe_name));
                }
            }
            p.site_id = p.site_id.take().or_else(|| flag_value(argv, &["--site", "-s"]).and_then(safe_id));
            if p.site_id.is_none() && matches!(call, Call::Restore | Call::Rollback) {
                p.site_id = restore_data(argv).map(|(site, _)| site);
            }
            p.target_kind = Some("site");
        }
        "cloudflare" => {
            let pages = urls(&both).into_iter().find(|u| host_of(u).is_some_and(|h| h.ends_with(".pages.dev")));
            let workers = labelled_url(&both, &["Version Preview URL:", "Preview URL:"]).or_else(|| urls(&both).into_iter().find(|u| host_of(u).is_some_and(|h| h.ends_with(".workers.dev"))));
            let version = labelled_word(&both, &["Current Version ID:", "Version ID:", "Deployment ID:"]).and_then(safe_id);
            if let Some(url) = pages.filter(|_| argv.iter().any(|w| w == "pages")) {
                p.target_kind = Some("pages");
                let host = host_of(&url).unwrap_or_default();
                let labels: Vec<&str> = host.split('.').collect();
                // `<hash>.<project>.pages.dev`, or `<project>.pages.dev`.
                if labels.len() >= 4 {
                    p.deploy_id = p.deploy_id.take().or_else(|| safe_id(labels[0]));
                    p.name = p.name.take().or_else(|| safe_name(labels[1]));
                } else {
                    p.name = p.name.take().or_else(|| safe_name(labels[0]));
                }
                p.url = p.url.take().or(Some(url));
                p.name = flag_value(argv, &["--project-name"]).and_then(safe_name).or(p.name.take());
                p.branch = p.branch.take().or_else(|| flag_value(argv, &["--branch"]).and_then(safe_branch));
                p.commit = p.commit.take().or_else(|| flag_value(argv, &["--commit-hash"]).and_then(safe_commit));
            } else {
                p.target_kind = Some("worker");
                p.url = p.url.take().or(workers.clone());
                p.deploy_id = p.deploy_id.take().or(version);
                let named = flag_value(argv, &["--name", "--script-name", "--script"]).and_then(safe_name);
                let from_host = workers.as_deref().and_then(host_of).and_then(|h| h.split('.').next().map(str::to_owned)).and_then(|label| safe_name(&label));
                p.name = named.or(p.name.take()).or(from_host);
            }
        }
        "railway" => {
            for url in urls(&both) {
                let Some(host) = host_of(&url) else { continue };
                if host == "railway.com" || host == "railway.app" {
                    // `…/project/<id>/service/<id>?id=<deployment>`.
                    let path: Vec<&str> = url.split(['/', '?', '&', '#']).collect();
                    if let Some(at) = path.iter().position(|w| *w == "project") {
                        p.project_id = p.project_id.take().or_else(|| path.get(at + 1).and_then(|id| safe_id(id)));
                    }
                    if let Some(id) = path.iter().find_map(|w| w.strip_prefix("id=")) {
                        p.deploy_id = p.deploy_id.take().or_else(|| safe_id(id));
                    }
                    if p.url.is_none() {
                        p.url = Some(url.clone());
                    }
                } else if p.url.as_deref().is_none_or(dashboard) {
                    p.url = Some(url);
                }
            }
            p.service_name = flag_value(argv, &["--service", "-s"]).and_then(safe_id);
            p.name = p.name.take().or_else(|| p.service_name.clone());
            p.target_kind = Some("service");
            if has_flag(argv, &["--detach", "-d"]) && p.status.is_none() && ok {
                p.status = Some("building");
            }
        }
        "flyctl" => {
            if let Some(image) = labelled_word(&both, &["image:", "Image:"]).and_then(safe_image) {
                if let Some(tag) = image.rsplit(':').next().filter(|t| t.starts_with("deployment-")) {
                    p.deploy_id = p.deploy_id.take().or_else(|| safe_id(tag));
                }
                p.image_ref = Some(image);
            }
            p.url = p.url.take().or_else(|| labelled_url(&both, &["deployed app at"])).or_else(|| urls(&both).into_iter().find(|u| host_of(u).is_some_and(|h| h.ends_with(".fly.dev"))));
            let app = flag_value(argv, &["--app", "-a"]).and_then(safe_id);
            p.name = app.clone().and_then(|a| safe_name(&a)).or(p.name.take()).or_else(|| p.url.as_deref().and_then(host_of).and_then(|h| h.split('.').next().and_then(safe_name)));
            p.project_id = p.project_id.take().or(app);
            p.target_kind = Some("app");
            // A deploy with no image read (one built elsewhere): its
            // release number stands for the deploy.
            if p.deploy_id.is_none() {
                p.deploy_id = labelled_word(&both, &["Release v", "release v"]).map(|v| format!("v{}", v.trim_end_matches(|c: char| !c.is_ascii_digit()))).and_then(|v| safe_id(&v));
            }
        }
        _ => {}
    }
    if p.environment.is_none() || matches!(call, Call::Promote | Call::Rollback | Call::Restore) {
        p.environment = Some(match call {
            Call::Deploy(env) if p.environment != Some(Env::Production) => env,
            _ => p.environment.unwrap_or(call_env),
        });
        if matches!(call, Call::Promote | Call::Rollback | Call::Restore) {
            p.environment = Some(Env::Production);
        }
    }
    if p.name.is_none() {
        p.name = p.url.as_deref().and_then(host_of).and_then(|h| h.split('.').next().and_then(safe_name));
    }
    if p.status.is_none() {
        p.status = Some(if ok { "ready" } else { "failed" });
    }
    if !ok {
        p.status = Some("failed");
    }
    p.warnings = warnings_of(stderr);
    p
}

/// The site and deploy a `netlify api restoreSiteDeploy --data '{…}'` names.
fn restore_data(argv: &[String]) -> Option<(String, String)> {
    let data: Value = serde_json::from_str(flag_value(argv, &["--data", "-d"])?).ok()?;
    Some((safe_id(data.get("site_id")?.as_str()?)?, safe_id(data.get("deploy_id")?.as_str()?)?))
}

/// The deploy a promote or rollback call names: `vercel promote <url|id>`,
/// `vercel rollback <url|id>`, Netlify's `--data` deploy.
fn named_target(integration: &str, argv: &[String]) -> Option<String> {
    match integration {
        "vercel" => plain_words(argv, &VERCEL_VALUE_FLAGS).get(1).map(|w| (*w).to_owned()),
        "netlify" => restore_data(argv).map(|(_, deploy)| deploy),
        "cloudflare" => flag_value(argv, &["--version-id"]).map(str::to_owned),
        _ => None,
    }
}

/// Whether `target` (an id, an address or a bare host, as a CLI takes it)
/// names the deploy `snapshot` keeps.
fn names_deploy(snapshot: &Value, target: &str) -> bool {
    let address = |t: &str| safe_url(t).or_else(|| safe_url(&format!("https://{t}"))).map(|u| u.trim_end_matches('/').to_owned());
    let id = |t: &str| if word(snapshot, "provider") == Some("vercel") { vercel_page(t).map(|(_, _, id)| id).or_else(|| vercel_id(t)) } else { safe_id(t) };
    word(snapshot, "deploy_id").is_some_and(|kept| kept == target || id(target).is_some_and(|t| id(kept) == Some(t))) || address(target).is_some_and(|t| word(snapshot, "url").and_then(address) == Some(t))
}

// ----------------------------------------------------------------- snapshots

/// The last healthy Production deploy a snapshot stands on: itself when it
/// is one (ready, or rolled back to), else the one it carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Healthy {
    pub deploy_id: String,
    pub url: Option<String>,
    pub commit: Option<String>,
}

/// [`Healthy`] of a head snapshot.
pub fn healthy_of(head: &Value) -> Option<Healthy> {
    let s = |k: &str| head.get(k).and_then(Value::as_str);
    // Production as it stands: a ready deploy, or the one a rollback put back.
    if s("environment") == Some("production") && matches!(s("status"), Some("ready" | "rolled_back")) {
        return Some(Healthy { deploy_id: safe_id(s("deploy_id")?)?, url: s("url").and_then(safe_url), commit: s("commit").and_then(safe_commit) });
    }
    Some(Healthy { deploy_id: safe_id(s("previous_healthy_deploy_id")?)?, url: s("previous_healthy_url").and_then(safe_url), commit: s("previous_healthy_commit").and_then(safe_commit) })
}

/// A snapshot's word at `key`.
fn word<'a>(snapshot: &'a Value, key: &str) -> Option<&'a str> {
    snapshot.get(key).and_then(Value::as_str)
}

/// Whether a ready preview of `snapshot`'s provider can be put on
/// Production from Pill: Vercel always, Netlify with its site
/// ([`plan_promote_argv`]).
pub fn promotable(snapshot: &Value) -> bool {
    word(snapshot, "status") == Some("ready") && word(snapshot, "environment").is_some_and(|e| e != "production") && plan_promote_argv(snapshot).is_ok()
}

/// Whether `snapshot`'s Production can go back to its previous healthy
/// deploy from Pill.
pub fn rollbackable(snapshot: &Value) -> bool {
    word(snapshot, "environment") == Some("production") && word(snapshot, "status") == Some("ready") && plan_rollback_argv(snapshot).is_ok()
}

/// A word put on a command line by the hub: refused when it could be read
/// as a flag or holds a control character.
fn arg(text: &str, what: &str) -> Result<String, String> {
    if text.is_empty() || text.starts_with('-') || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("the {what} is not one Pill puts on a command line"));
    }
    Ok(text.to_owned())
}

/// Vercel's `--scope <team>` the deploy ran under, when it was read: its
/// provenance, never a route Pill chose.
fn vercel_scope(snapshot: &Value) -> Result<Vec<String>, String> {
    match word(snapshot, "team_slug") {
        Some(team) => {
            let team = safe_id(team).ok_or("the Vercel team is not one Pill reads")?;
            Ok(vec!["--scope".into(), arg(&team, "team")?])
        }
        None => Ok(Vec::new()),
    }
}

/// Why a provider's deploys are neither promoted nor rolled back from Pill:
/// Railway's and Fly.io's environments change on their own dashboards, and
/// Cloudflare's CLI mutation flags are not yet proven against the live CLI.
fn unsupported(provider: &str, what: &str) -> String {
    format!("{} deploys are not {what} from Pill yet: use its own dashboard", provider_name(provider).unwrap_or(provider))
}

/// The command line that puts a ready preview on Production: Vercel's
/// `promote` (under the team it was deployed to), Netlify's
/// `restoreSiteDeploy`. Every word from the validated snapshot, never a
/// flag. Unsupported for Cloudflare, Railway and Fly.io.
pub fn plan_promote_argv(snapshot: &Value) -> Result<Vec<String>, String> {
    let deploy = word(snapshot, "deploy_id").and_then(safe_id).ok_or("the snapshot names no deploy Pill reads")?;
    let provider = word(snapshot, "provider").unwrap_or_default();
    match provider {
        "vercel" => {
            let target = word(snapshot, "url").and_then(safe_url).unwrap_or(deploy);
            Ok([vec!["promote".to_owned(), arg(&target, "deploy")?, "--yes".to_owned()], vercel_scope(snapshot)?].concat())
        }
        "netlify" => netlify_restore(snapshot, &deploy),
        "cloudflare" | "railway" | "flyctl" => Err(unsupported(provider, "promoted")),
        _ => Err("not a web deploy Pill knows".into()),
    }
}

/// Netlify's `api restoreSiteDeploy` of `deploy` on the snapshot's site.
fn netlify_restore(snapshot: &Value, deploy: &str) -> Result<Vec<String>, String> {
    let site = word(snapshot, "site_id").and_then(safe_id).ok_or("Netlify needs the deploy's site")?;
    let data = json!({ "site_id": arg(&site, "site")?, "deploy_id": arg(deploy, "deploy")? }).to_string();
    Ok(vec!["api".into(), "restoreSiteDeploy".into(), "--data".into(), data])
}

/// The command line that puts Production back on the previous healthy
/// deploy: Vercel's `rollback` (under the team it was deployed to),
/// Netlify's `restoreSiteDeploy`. Unsupported for Cloudflare, Railway and
/// Fly.io.
pub fn plan_rollback_argv(snapshot: &Value) -> Result<Vec<String>, String> {
    let previous = word(snapshot, "previous_healthy_deploy_id").and_then(safe_id).ok_or("there is no previous healthy deploy to go back to")?;
    let provider = word(snapshot, "provider").unwrap_or_default();
    match provider {
        "vercel" => {
            let target = word(snapshot, "previous_healthy_url").and_then(safe_url).unwrap_or_else(|| previous.clone());
            Ok([vec!["rollback".to_owned(), arg(&target, "deploy")?, "--yes".to_owned()], vercel_scope(snapshot)?].concat())
        }
        "netlify" => netlify_restore(snapshot, &previous),
        "cloudflare" | "railway" | "flyctl" => Err(unsupported(provider, "rolled back")),
        _ => Err("not a web deploy Pill knows".into()),
    }
}

/// What a new revision is: the deploy read, where it stands, and what it
/// came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Next<'a> {
    pub provider: &'a str,
    pub parsed: &'a Parsed,
    pub environment: Env,
    pub status: &'static str,
    pub profile: Option<&'a str>,
    pub promoted_from: Option<String>,
    pub rolled_back_to: Option<String>,
    pub published_at: Millis,
}

/// The release snapshot of `next` over `head` (the deliverable's head
/// snapshot, if any) as revision `revision`: its last healthy Production
/// deploy carried forward (never itself), whether it can be promoted or
/// rolled back from Pill, its provider's own fields when they were read.
/// None when the deploy has no id or no address Pill trusts.
pub fn snapshot(next: &Next<'_>, head: Option<&Value>, revision: u64) -> Option<Value> {
    let p = next.parsed;
    let deploy_id = p.deploy_id.clone()?;
    let url = p.url.clone()?;
    let name = p.name.clone().unwrap_or_else(|| provider_name(next.provider).unwrap_or("Web deploy").to_owned());
    let carried = |k: &str| head.and_then(|h| word(h, k)).and_then(safe_id);
    // The deploy this one stands on: the head's healthy Production deploy,
    // unless that is this very deploy (then the one before it).
    let healthy = head.and_then(healthy_of).filter(|h| h.deploy_id != deploy_id).or_else(|| {
        let h = head?;
        let id = word(h, "previous_healthy_deploy_id").and_then(safe_id).filter(|id| *id != deploy_id)?;
        Some(Healthy { deploy_id: id, url: word(h, "previous_healthy_url").and_then(safe_url), commit: word(h, "previous_healthy_commit").and_then(safe_commit) })
    });
    // A rollback lands on the healthy deploy itself: none stands under it.
    let healthy = if next.status == "rolled_back" { None } else { healthy };
    let mut out = json!({
        "schema": 1,
        "kind": "web_deploy",
        "provider": next.provider,
        "provider_name": provider_name(next.provider).unwrap_or("Web deploy"),
        "deploy_id": deploy_id,
        "url": url,
        "target_domain": p.target_domain.clone().or_else(|| head.and_then(|h| word(h, "target_domain")).and_then(safe_host).filter(|_| next.environment == Env::Production)),
        "name": name,
        "environment": next.environment.as_str(),
        "status": next.status,
        "branch": p.branch,
        "commit": p.commit,
        "revision": revision.max(1),
        "build_duration_ms": p.build_duration_ms,
        "profile": next.profile.and_then(safe_id),
        "previous_healthy_deploy_id": healthy.as_ref().map(|h| h.deploy_id.clone()),
        "previous_healthy_url": healthy.as_ref().and_then(|h| h.url.clone()),
        "previous_healthy_commit": healthy.as_ref().and_then(|h| h.commit.clone()),
        "can_promote": false,
        "can_rollback": false,
        "promoted_from_deploy_id": next.promoted_from.as_deref().and_then(safe_id),
        "rolled_back_to_deploy_id": next.rolled_back_to.as_deref().and_then(safe_id),
        "warnings": p.warnings.iter().filter_map(|w| one_line(w, WARNING_MOST)).take(WARNINGS_MOST).collect::<Vec<_>>(),
        "published_at": next.published_at,
    });
    let target_kind = p.target_kind.or_else(|| head.and_then(|h| word(h, "target_kind")).and_then(|k| ["worker", "pages", "site", "service", "app"].into_iter().find(|w| *w == k)));
    let fields = [
        ("target_kind", target_kind.map(str::to_owned)),
        ("site_id", p.site_id.clone().or_else(|| carried("site_id"))),
        ("project_id", p.project_id.clone().or_else(|| carried("project_id"))),
        ("service_name", p.service_name.clone().or_else(|| carried("service_name"))),
        ("image_ref", p.image_ref.clone()),
        ("team_slug", p.team_slug.clone().or_else(|| carried("team_slug"))),
    ];
    for (key, value) in fields {
        if let Some(value) = value {
            out[key] = json!(value);
        }
    }
    out["can_promote"] = json!(promotable(&out));
    out["can_rollback"] = json!(healthy.is_some() && rollbackable(&out));
    Some(out)
}

/// A revision's one-line summary: `Deploy #3, Preview ready`.
fn summary_of(snapshot: &Value) -> String {
    let env = match word(snapshot, "environment") {
        Some("production") => "Prod",
        Some("staging") => "Staging",
        _ => "Preview",
    };
    let status = word(snapshot, "status").unwrap_or("ready").replace('_', " ");
    let revision = snapshot.get("revision").and_then(Value::as_u64).unwrap_or(1);
    one_line(&format!("Deploy #{revision}, {env} {status}"), pill_proto::REVISION_SUMMARY_MOST).unwrap_or_default()
}

/// The snapshot a web deploy revision holds, read and checked: none for any
/// other.
fn read_snapshot(bytes: &[u8]) -> Option<Value> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let ok = value.get("schema").and_then(Value::as_u64) == Some(1)
        && word(&value, "kind") == Some("web_deploy")
        && word(&value, "provider").is_some_and(is_provider)
        && word(&value, "deploy_id").and_then(safe_id).is_some()
        && word(&value, "url").and_then(safe_url).is_some()
        && word(&value, "environment").and_then(Env::of).is_some()
        && word(&value, "status").is_some_and(|s| STATUSES.contains(&s));
    ok.then_some(value)
}

// ----------------------------------------------------------------- the book

/// One provider project's deploys land one at a time: its head read and
/// built on in order.
fn lock_of(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
    if locks.len() > 512 {
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    locks.entry(key.to_owned()).or_default().clone()
}

/// One deliverable's deploys, promotions, rollbacks and promotion asks, one
/// at a time.
fn lock_for(deliverable: &DeliverableId) -> Arc<tokio::sync::Mutex<()>> {
    lock_of(&format!("deliverable:{deliverable}"))
}

/// The hub's open promotion asks on `deliverable` withdrawn: a new
/// Production deploy, promotion or rollback leaves them standing on a
/// Production that is gone.
async fn withdraw_promote_asks(way: &WayIn, deliverable: &Deliverable) {
    let Some(thread) = deliverable.thread.clone() else { return };
    let id = deliverable.id.clone();
    let open: Vec<AskId> = way
        .record
        .read(move |store| Ok(store.open_asks_of_thread(&thread)?.into_iter().filter(|ask| ask.state == AskState::Open && promotes(ask, &id, None)).map(|ask| ask.id).collect()))
        .await
        .unwrap_or_default();
    for ask in open {
        let withdraw = json!({ "ask": ask, "note": "Production changed since this was asked" });
        let Ok(withdraw) = serde_json::from_value::<pill_proto::command::AskWithdraw>(withdraw) else { continue };
        if let Err(err) = way.record.hub(format!("web-deploy-withdraw:{}", way.fresh_ulid()), Command::AskWithdraw(withdraw)).await {
            eprintln!("pill-hub: a stale web deploy promotion ask was not withdrawn: {err}");
        }
    }
}

/// A command applied to the record as `actor`, from its words, under a
/// fresh id: straight to the record, never back through the way in (the
/// owner's commands here are themselves answered on the way in).
async fn send(way: &WayIn, actor: &Actor, name: &str, args: Value) -> Result<Output, Rejected> {
    let command: Command = crate::tool_args::command(name, args).map_err(|err| Rejected::invalid(format!("`{name}`: {err}")))?;
    way.record.apply(pill_proto::Envelope::new(format!("web-deploy:{}", way.fresh_ulid()), actor.clone(), command)).await.map(|applied| applied.output)
}

/// A deliverable's row.
async fn find(way: &WayIn, id: &DeliverableId) -> Result<Option<Deliverable>, String> {
    let id = id.clone();
    way.record.read(move |store| store.find::<Deliverable>(id.as_str())).await.map_err(|err| err.to_string())
}

/// A revision's snapshot, read as the hub: none when it is not a web
/// deploy's.
async fn snapshot_at(way: &WayIn, deliverable: &Deliverable, revision: &DeliverableRevisionId) -> Result<Option<(DeliverableRevision, Value)>, String> {
    let id = revision.clone();
    let Some(row) = way.record.read(move |store| store.find::<DeliverableRevision>(id.as_str())).await.map_err(|err| err.to_string())? else { return Ok(None) };
    if row.deliverable != deliverable.id {
        return Ok(None);
    }
    let bytes = crate::deliverables::materialized(way, &way.record, deliverable, row.clone()).await?;
    Ok(read_snapshot(&bytes).map(|snapshot| (row, snapshot)))
}

/// The head's snapshot, when the head is a web deploy's.
async fn head_of(way: &WayIn, deliverable: &Deliverable) -> Option<Value> {
    let head = deliverable.head_revision.as_ref()?;
    snapshot_at(way, deliverable, head).await.ok().flatten().map(|(_, snapshot)| snapshot)
}

/// Whether a deliverable is a web deploy's release.
fn web_release(deliverable: &Deliverable) -> Option<(String, String)> {
    let DeliverableSource::Provider { provider, external_id, .. } = &deliverable.source else { return None };
    let media = deliverable.media_type.split(';').next().unwrap_or_default().trim();
    (is_provider(provider) && media == RELEASE_MEDIA_TYPE).then(|| (provider.clone(), external_id.clone()))
}

/// A revision of `deliverable`, built by `build` on its head as it is
/// (its snapshot and the next revision's number), committed as `actor`: a
/// head that moved meanwhile is read again and built on once more.
async fn commit<F>(way: &WayIn, actor: &Actor, deliverable: &Deliverable, build: F) -> Result<(DeliverableRevisionId, Value), String>
where
    F: Fn(Option<&Value>, u64) -> Option<Value>,
{
    let mut current = deliverable.clone();
    for attempt in 0..2 {
        let head = head_of(way, &current).await;
        let snapshot = build(head.as_ref(), current.revision_count.saturating_add(1)).ok_or("the deploy's id or address is not one Pill keeps")?;
        let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|_| "the release card could not be written".to_owned())?;
        let provider = word(&snapshot, "provider").unwrap_or("web");
        let file_name = format!("{provider}-deploy-rev-{}.json", snapshot.get("revision").and_then(Value::as_u64).unwrap_or(1));
        let attachment = crate::deliverables::keep_new(way, &bytes, &file_name, RELEASE_MEDIA_TYPE, current.project.as_ref()).await.map_err(|err| err.to_string())?;
        let mut args = json!({
            "deliverable": current.id,
            "state": "committed",
            "content_ref": { "kind": "attachment", "attachment": attachment },
            "sha256": pill_proto::sha256_hex(&bytes),
            "byte_size": bytes.len(),
            "summary": summary_of(&snapshot),
            "external_version": format!("rev-{}", snapshot.get("revision").and_then(Value::as_u64).unwrap_or(1)),
        });
        if let Some(head) = &current.head_revision {
            args["expect_head"] = json!(head);
            args["parents"] = json!([head]);
        }
        match send(way, actor, "deliverable.commit_revision", args).await {
            Ok(Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } }) => {
                // A failed or unfinished deploy leaves Production as it was.
                if word(&snapshot, "environment") == Some("production") && matches!(word(&snapshot, "status"), Some("ready" | "rolled_back")) {
                    withdraw_promote_asks(way, &current).await;
                }
                return Ok((revision, snapshot));
            }
            Ok(_) => {
                crate::deliverables::forget_kept(way, &attachment).await;
                return Err("the record answered the revision with something else".into());
            }
            Err(Rejected::Conflict { .. }) if attempt == 0 => {
                crate::deliverables::forget_kept(way, &attachment).await;
                current = find(way, &deliverable.id).await?.ok_or("the deliverable is no longer there")?;
            }
            Err(refused) => {
                crate::deliverables::forget_kept(way, &attachment).await;
                return Err(refused.to_string());
            }
        }
    }
    Err("the deliverable's head kept moving".into())
}

/// The release deliverable of `provider`'s `external_id`: registered as
/// `actor` (filed under `outcome` when the record takes it), found again
/// when it is there, brought back when archived.
async fn register(way: &WayIn, actor: &Actor, provider: &str, external_id: &str, url: &str, name: &str, outcome: Option<&pill_proto::OutcomeId>) -> Result<Deliverable, String> {
    let mut args = json!({
        "name": one_line(name, pill_proto::DELIVERABLE_NAME_MOST).unwrap_or_else(|| "Web deploy".to_owned()),
        "media_type": RELEASE_MEDIA_TYPE,
        "source": { "kind": "provider", "provider": provider, "external_id": external_id, "url": url },
    });
    let registered = match outcome {
        Some(outcome) => {
            let mut filed = args.clone();
            filed["outcome"] = json!(outcome);
            match send(way, actor, "deliverable.register", filed).await {
                Ok(output) => Ok(output),
                Err(_) => send(way, actor, "deliverable.register", args.take()).await,
            }
        }
        None => send(way, actor, "deliverable.register", args.take()).await,
    }
    .map_err(|refused| refused.to_string())?;
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: id, .. } } = registered else {
        return Err("the record answered the registration with something else".into());
    };
    let deliverable = find(way, &id).await?.ok_or("the registered deliverable is not there")?;
    if web_release(&deliverable).is_none() {
        return Err(format!("{} already holds this deploy as {}", deliverable.id, deliverable.media_type));
    }
    if deliverable.archived {
        send(way, actor, "deliverable.archive", json!({ "deliverable": id, "archived": false })).await.map_err(|refused| refused.to_string())?;
        return find(way, &id).await?.ok_or_else(|| "the deliverable is no longer there".to_owned());
    }
    Ok(deliverable)
}

// ------------------------------------------------------------- after a run

/// Whether a run of `integration` with `argv` is one whose output the hook
/// reads (`integration_exec`'s `output_file` keeps a view for it).
pub fn reads_output(integration: &str, argv: &[String]) -> bool {
    is_provider(integration) && classify(integration, argv).is_some()
}

/// What a deploy, promote or rollback call adds to `integration_exec`'s
/// answer once it is kept as its project's release deliverable:
/// `deliverable_id`, `revision_id` and a `web_deploy` summary; or, the run
/// having happened either way, a `web_deploy_warning` saying why it was
/// not kept. Nothing for any other call, nor on a hub that does not offer
/// [`FEATURE`]. Never fails the run.
pub async fn after_exec(way: &WayIn, thread: &ThreadId, profile: Option<&IntegrationProfileRow>, integration: &str, argv: &[String], out: &IntegrationRunOutput) -> Map<String, Value> {
    if !way.offers_feature(FEATURE) {
        return Map::new();
    }
    let mut extra = Map::new();
    let Some(call) = classify(integration, argv) else { return extra };
    let ok = out.exit_code == Some(0);
    let parsed = parse(integration, call, argv, &out.stdout, &out.stderr, ok);
    match Box::pin(keep_run(way, thread, profile, integration, call, argv, parsed)).await {
        Ok(Some((deliverable, revision, snapshot))) => {
            extra.insert("deliverable_id".into(), json!(deliverable));
            extra.insert("revision_id".into(), json!(revision));
            extra.insert(
                "web_deploy".into(),
                json!({
                    "provider": snapshot["provider"],
                    "deploy_id": snapshot["deploy_id"],
                    "url": snapshot["url"],
                    "environment": snapshot["environment"],
                    "status": snapshot["status"],
                    "revision": snapshot["revision"],
                    "can_promote": snapshot["can_promote"],
                    "can_rollback": snapshot["can_rollback"],
                    "previous_healthy_deploy_id": snapshot["previous_healthy_deploy_id"],
                    "promoted_from_deploy_id": snapshot["promoted_from_deploy_id"],
                }),
            );
        }
        Ok(None) => {}
        Err(why) if ok => {
            extra.insert("web_deploy_warning".into(), json!(format!("the deploy ran, but Pill could not keep it as a release card: {}", super::appdrop::redact(&why, None))));
        }
        Err(_) => {}
    }
    extra
}

/// A followed run kept: its deliverable, new revision and snapshot. None
/// when it said nothing Pill could keep (a failed run with no deploy).
async fn keep_run(way: &WayIn, thread: &ThreadId, profile: Option<&IntegrationProfileRow>, integration: &str, call: Call, argv: &[String], mut parsed: Parsed) -> Result<Option<(DeliverableId, DeliverableRevisionId, Value)>, String> {
    let ok = parsed.status != Some("failed");
    let id = thread.clone();
    let row = way.record.read(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| err.to_string())?.ok_or("the thread is gone")?;
    let outcome = match row.outcomes.as_slice() {
        [one] if row.project.is_some() => Some(one.clone()),
        _ => None,
    };
    let actor = Actor::Thread { thread: thread.clone() };
    // A promote or rollback names its deploy but prints little of it: the
    // release that keeps that deploy is the one it lands on, never a card of
    // its own, and what is known of the deploy fills the rest.
    let named = named_target(integration, argv);
    let known = match named.as_deref() {
        Some(target) if !matches!(call, Call::Deploy(_)) => known_deploy(way, &row, integration, target).await,
        _ => None,
    };
    // Vercel ends with 0 for more than a promotion or rollback done.
    match parsed.vercel {
        Some(VercelSaid::Skipped) => return Err("Vercel skipped it: Production did not change".into()),
        Some(VercelSaid::Unsettled) => return Err("Vercel has not said Production changed: check Vercel".into()),
        Some(VercelSaid::Building | VercelSaid::Done) | None => {}
    }
    // A preview promoted is built again: the deploy is the new one, never
    // the preview, which only says where it came from.
    let building = parsed.vercel == Some(VercelSaid::Building);
    if building {
        parsed.url = parsed.url.take().or_else(|| parsed.inspect_url.clone());
    }
    if let Some((_, deploy)) = &known {
        if !building {
            parsed.deploy_id = word(deploy, "deploy_id").and_then(safe_id);
            parsed.url = word(deploy, "url").and_then(safe_url);
        }
        parsed.name = word(deploy, "name").and_then(safe_name);
        parsed.commit = parsed.commit.take().or_else(|| word(deploy, "commit").and_then(safe_commit));
        parsed.branch = parsed.branch.take().or_else(|| word(deploy, "branch").and_then(safe_branch));
    }
    if parsed.deploy_id.is_none() || parsed.url.is_none() {
        return if ok { Err("the deploy's id or address was not in its output".into()) } else { Ok(None) };
    }
    let deliverable = match &known {
        Some((deliverable, _)) => deliverable.clone(),
        None => {
            let Some(name) = parsed.name.clone().or_else(|| parsed.site_id.clone()) else {
                return if ok { Err("the deploy's project name was not in its output".into()) } else { Ok(None) };
            };
            let external_id = external_id_of(integration, &parsed, &name).ok_or("the deploy's project name is not one Pill keeps")?;
            register(way, &actor, integration, &external_id, parsed.url.as_deref().unwrap_or_default(), &name, outcome.as_ref()).await?
        }
    };
    let lock = lock_for(&deliverable.id);
    let _held = lock.lock().await;
    let deliverable = find(way, &deliverable.id).await?.ok_or("the deliverable is no longer there")?;
    let head = head_of(way, &deliverable).await;
    // A deploy published again is a rollback when it is the one Production
    // stood on before.
    let rolled = call == Call::Restore && ok && head.as_ref().is_some_and(|h| word(h, "previous_healthy_deploy_id") == parsed.deploy_id.as_deref());
    let rolled = rolled || (call == Call::Rollback && ok);
    let status = if !ok { "failed" } else if rolled { "rolled_back" } else { parsed.status.unwrap_or("ready") };
    let environment = parsed.environment.unwrap_or(Env::Preview);
    let promoted_from = match call {
        Call::Promote | Call::Restore if !rolled => known.as_ref().map(|(_, deploy)| deploy).or(head.as_ref().filter(|_| !building)).filter(|d| word(d, "environment") != Some("production")).and_then(|d| word(d, "deploy_id")).map(str::to_owned),
        _ => None,
    };
    let rolled_back_to = rolled.then(|| parsed.deploy_id.clone()).flatten();
    let slug = profile.map(|p| p.slug.clone());
    let now = way.clock.now();
    let (revision, snapshot) = commit(way, &actor, &deliverable, |head, revision| {
        let next = Next { provider: integration, parsed: &parsed, environment, status, profile: slug.as_deref(), promoted_from: promoted_from.clone(), rolled_back_to: rolled_back_to.clone(), published_at: now };
        snapshot(&next, head, revision)
    })
    .await?;
    Ok(Some((deliverable.id, revision, snapshot)))
}

/// The most revisions looked through for the deploy a call names.
const KNOWN_MOST: usize = 200;

/// The release that keeps the deploy a promote or rollback names, and that
/// deploy's newest snapshot: the CLI says neither its project nor its id.
/// Looked for among `integration`'s releases of the thread's own project (a
/// projectless thread's own), newest first.
async fn known_deploy(way: &WayIn, row: &Thread, integration: &str, target: &str) -> Option<(Deliverable, Value)> {
    let (project, thread, provider) = (row.project.clone(), row.id.clone(), integration.to_owned());
    let kept: Vec<(Deliverable, DeliverableRevisionId)> = way
        .record
        .read(move |store| {
            let releases: HashMap<DeliverableId, Deliverable> = store
                .all::<Deliverable>()?
                .into_iter()
                .filter(|d| d.project == project && (project.is_some() || d.thread.as_ref() == Some(&thread)) && web_release(d).is_some_and(|(p, _)| p == provider))
                .map(|d| (d.id.clone(), d))
                .collect();
            let mut revisions: Vec<DeliverableRevision> = if releases.is_empty() { Vec::new() } else { store.all::<DeliverableRevision>()? };
            revisions.retain(|r| r.state == RevisionState::Committed && releases.contains_key(&r.deliverable));
            revisions.sort_by_key(|r| std::cmp::Reverse(r.created_rev));
            Ok(revisions.into_iter().take(KNOWN_MOST).filter_map(|r| releases.get(&r.deliverable).map(|d| (d.clone(), r.id))).collect())
        })
        .await
        .ok()?;
    for (deliverable, revision) in kept {
        if let Ok(Some((_, snapshot))) = snapshot_at(way, &deliverable, &revision).await {
            if names_deploy(&snapshot, target) {
                return Some((deliverable, snapshot));
            }
        }
    }
    None
}

/// The provider document id a deploy's release goes by: its project's own
/// id where the provider gave one (a Vercel team's project, a Netlify site,
/// a Railway project's service, a Cloudflare Worker or Pages project), so
/// two teams' `web` never share a card; else its name.
fn external_id_of(integration: &str, parsed: &Parsed, name: &str) -> Option<String> {
    let scoped = match integration {
        "vercel" => parsed.team_slug.as_ref().map(|team| format!("{team}:{name}")),
        "netlify" => parsed.site_id.clone(),
        "railway" => parsed.project_id.as_ref().map(|project| format!("{project}:{}", parsed.service_name.as_deref().unwrap_or(name))),
        "cloudflare" => parsed.target_kind.map(|kind| format!("{kind}:{name}")),
        _ => None,
    };
    safe_id(&scoped.unwrap_or_else(|| name.to_owned()).replace(' ', "-"))
}

// ------------------------------------------------------------- the owner's

/// The web deploy a command names (`deliverable`, `revision`: the head when
/// left out), read and checked.
async fn named(way: &WayIn, args: &Value) -> Result<(Deliverable, DeliverableRevision, Value), Rejected> {
    let id: DeliverableId = args.get("deliverable").and_then(Value::as_str).and_then(|s| s.parse().ok()).ok_or_else(|| Rejected::invalid("name the `deliverable`, a web deploy's release"))?;
    let deliverable = find(way, &id).await.map_err(|error| Rejected::Failed { error })?.ok_or_else(|| Rejected::invalid(format!("there is no deliverable {id}")))?;
    if web_release(&deliverable).is_none() {
        return Err(Rejected::invalid("that deliverable is not a web deploy"));
    }
    let revision: DeliverableRevisionId = match args.get("revision").and_then(Value::as_str) {
        Some(given) => given.parse().map_err(|_| Rejected::invalid("`revision` is a revision's id"))?,
        None => deliverable.head_revision.clone().ok_or_else(|| Rejected::invalid("the deploy has no revision yet"))?,
    };
    let (row, snapshot) = snapshot_at(way, &deliverable, &revision).await.map_err(|error| Rejected::Failed { error })?.ok_or_else(|| Rejected::invalid("that revision is not a web deploy of this deliverable"))?;
    if row.state != RevisionState::Committed {
        return Err(Rejected::invalid("that revision is not committed"));
    }
    Ok((deliverable, row, snapshot))
}

fn applied(output: Output, way: &WayIn) -> Applied {
    Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false }
}

/// Whether `ask` is the hub's promotion ask for `deliverable` (and its
/// `deploy`, when named).
fn promotes(ask: &Ask, deliverable: &DeliverableId, deploy: Option<&str>) -> bool {
    matches!(ask.raised.by, Actor::Hub)
        && ask.part(PROMOTE_PART).is_some_and(|part| match &part.spec {
            PartSpec::PreflightApproval { category: PreflightKind::Deploy, deliverables, facts, .. } => deliverables.first().is_some_and(|d| &d.deliverable == deliverable) && deploy.is_none_or(|deploy| facts.iter().any(|f| f.label == "Deploy" && f.value == deploy)),
            _ => false,
        })
}

/// `integration.web_deploy_promote_ask`: the owner's ask to put a ready
/// preview on Production, raised by the hub in Inbox on the deploy's
/// thread, pinning its release; one already open for that deploy is
/// given back as it is.
pub async fn promote_ask(way: &WayIn, actor: &Actor, args: &Value) -> Result<Applied, Rejected> {
    owner_only(way, actor, WEB_DEPLOY_PROMOTE_ASK_COMMAND).await?;
    let Actor::Member { member: owner } = actor else { return Err(Rejected::MembersOnly { command: WEB_DEPLOY_PROMOTE_ASK_COMMAND.to_owned() }) };
    let (deliverable, revision, snapshot) = named(way, args).await?;
    if word(&snapshot, "environment") == Some("production") {
        return Err(Rejected::invalid("that deploy is on Production already"));
    }
    if word(&snapshot, "status") != Some("ready") {
        return Err(Rejected::invalid("only a ready preview goes to Production"));
    }
    plan_promote_argv(&snapshot).map_err(Rejected::invalid)?;
    let thread = deliverable.thread.clone().ok_or_else(|| Rejected::invalid("the deploy belongs to no thread to ask on"))?;
    let deploy = word(&snapshot, "deploy_id").unwrap_or_default().to_owned();
    // One ask per deploy, however fast the taps: the open one looked for and
    // a new one raised under the deliverable's lock.
    let lock = lock_for(&deliverable.id);
    let _held = lock.lock().await;
    let (asked, id, dep) = (thread.clone(), deliverable.id.clone(), deploy.clone());
    let open = way.record.read(move |store| Ok(store.open_asks_of_thread(&asked)?.into_iter().find(|ask| ask.state == AskState::Open && promotes(ask, &id, Some(dep.as_str()))))).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    if let Some(ask) = open {
        return Ok(applied(Output::Raised { ask: Box::new(ask) }, way));
    }
    if Going::on(&deliverable.id) {
        return Err(Rejected::invalid("a promotion of this deploy's app is still building"));
    }
    // Production as it stands now, not as it stood when the preview was
    // made: what the yes is held to ([`superseded`]).
    let current = find(way, &deliverable.id).await.map_err(|error| Rejected::Failed { error })?.ok_or_else(|| Rejected::invalid("the deploy's deliverable is gone"))?;
    let current_prod = head_of(way, &current).await.as_ref().and_then(healthy_of).map(|h| h.deploy_id);
    if current_prod.as_deref() == Some(deploy.as_str()) {
        return Err(Rejected::invalid("that deploy is on Production already"));
    }
    let provider = word(&snapshot, "provider").unwrap_or_default();
    let name = word(&snapshot, "name").unwrap_or("Web deploy");
    let url: String = word(&snapshot, "url").unwrap_or_default().chars().take(pill_proto::PREFLIGHT_VALUE_MOST).collect();
    let mut facts = vec![json!({ "label": "URL", "value": url })];
    for (label, key) in [("Domain", "target_domain"), ("Branch", "branch"), ("Commit", "commit")] {
        if let Some(value) = word(&snapshot, key) {
            facts.push(json!({ "label": label, "value": if key == "commit" { value.chars().take(7).collect::<String>() } else { value.to_owned() } }));
        }
    }
    facts.push(json!({ "label": "Deploy", "value": deploy }));
    // The yes is to a new build of this deploy, not to the one previewed.
    if provider == "vercel" {
        facts.push(json!({ "label": "Build", "value": "Rebuilds with Production settings" }));
    }
    if let Some(current) = &current_prod {
        facts.push(json!({ "label": CURRENT_PROD, "value": current }));
    }
    let env = if word(&snapshot, "environment") == Some("staging") { "Staging" } else { "Preview" };
    let mut part = json!({
        "id": PROMOTE_PART,
        "kind": "preflight_approval",
        "category": "deploy",
        "action": format!("Promote {} to Production", one_line(name, 80).unwrap_or_default()),
        "target": format!("{} {}", provider_name(provider).unwrap_or(provider), one_line(name, 120).unwrap_or_default()),
        "undo": "Roll back to the previous Prod deploy",
        "integration_id": provider,
        "facts": facts,
        "chips": [
            { "label": env, "tone": "quiet" },
            { "label": "Ready", "tone": "ok" },
            { "label": provider_name(provider).unwrap_or(provider), "tone": "quiet" },
        ],
        "deliverables": [{ "deliverable": deliverable.id, "revision": revision.id, "title": one_line(&deliverable.name, 80), "media_type": RELEASE_MEDIA_TYPE }],
        "approve_label": "Promote to Prod",
        "decline_label": "Keep on Preview",
        "outward_kind": "deploy",
    });
    if let Some(profile) = word(&snapshot, "profile").filter(|p| *p != DEFAULT_PROFILE) {
        part["profile"] = json!(profile);
    }
    // The owner's to answer, in a workspace of several members too.
    let raise = json!({ "thread": thread, "to": owner, "title": PROMOTE_TITLE, "parts": [part], "blocking": false });
    let raise: pill_proto::command::AskRaise = serde_json::from_value(raise).map_err(|err| Rejected::invalid(format!("the promotion ask could not be made: {err}")))?;
    let raised = way.record.hub(format!("web-deploy-ask:{}", way.fresh_ulid()), Command::AskRaise(raise)).await?;
    match raised.output {
        Output::Raised { ask } => Ok(applied(Output::Raised { ask }, way)),
        other => Ok(applied(other, way)),
    }
}

/// Why a run gave no answer.
#[derive(Clone, Debug, PartialEq)]
enum RunError {
    /// Refused or not sent: nothing changed at the provider.
    NotRun(String),
    /// Sent, and its machine went silent: it may have run.
    Unconfirmed(String),
}

impl From<String> for RunError {
    fn from(why: String) -> RunError {
        RunError::NotRun(why)
    }
}

impl From<&str> for RunError {
    fn from(why: &str) -> RunError {
        RunError::NotRun(why.to_owned())
    }
}

impl From<IntegrationCallError> for RunError {
    fn from(err: IntegrationCallError) -> RunError {
        // Its machine away before it was queued, or silent as what a removed
        // profile left was wiped first: the run itself was never sent.
        if err.is_transport() && !err.not_sent() {
            RunError::Unconfirmed(err.into_message())
        } else {
            RunError::NotRun(err.into_message())
        }
    }
}

/// One run of a web deploy's CLI on its profile's machine, at `standard`,
/// as the owner asked for it. A deploy that names the profile it ran as
/// runs as that profile alone, and is refused when it is gone (never
/// another's account); one that names none runs as the only profile, else
/// the default.
async fn run_for_owner(way: &WayIn, integration: &str, profile: Option<&str>, argv: &[String]) -> Result<IntegrationRunOutput, RunError> {
    let entry: Entry = way.custom_plugins.for_owner().get(integration).cloned().ok_or_else(|| format!("{} is not in this workspace's catalog", provider_name(integration).unwrap_or(integration)))?;
    let (key, wanted) = (integration.to_owned(), profile.map(str::to_owned));
    let (connection, row) = way
        .record
        .read(move |store| {
            let connection = store.integration_connection_of(&key)?;
            let profiles = store.integration_profiles_of(&key)?;
            let row = match wanted.as_deref() {
                Some(slug) => Some(profiles.iter().find(|p| p.slug == slug).cloned()),
                None => Some((profiles.len() == 1).then(|| profiles[0].clone()).or_else(|| profiles.iter().find(|p| p.slug == DEFAULT_PROFILE).cloned())),
            };
            Ok((connection, row))
        })
        .await
        .map_err(|err| err.to_string())?;
    let row = match (profile, row) {
        (Some(slug), Some(None)) => return Err(RunError::NotRun(format!("the {} profile `{slug}` this deploy ran as is gone: deploy again with a profile this project uses", provider_name(integration).unwrap_or(integration)))),
        (_, row) => row.flatten(),
    };
    let connection = connection.ok_or_else(|| format!("{} is not connected", provider_name(integration).unwrap_or(integration)))?;
    if !connection.enabled {
        return Err(RunError::NotRun(format!("{} is turned off in Settings, Integrations", provider_name(integration).unwrap_or(integration))));
    }
    let node = pair_node(Some(&connection), row.as_ref()).ok_or("no machine keeps this account")?;
    let slug = row.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let planned = plan_profile(&entry, row.as_ref(), plan_run_for_tier(&entry, &slug, CapabilityTier::Standard, argv)?)?;
    if let Some(row) = row.as_ref() {
        oauth_pkce::ensure_fresh(way, &entry, row, &node).await?;
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::Exec { run: planned, timeout_ms: RUN_MS, max_output_bytes: EXEC_OUTPUT_DEFAULT, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None };
    // Away before it was sent: not run. Silent once sent: nobody knows.
    if !files.node_online(&node) {
        return Err(RunError::NotRun(format!("{} is away", files.name_of(&node))));
    }
    match files.integration_checked_planned(&node, &Planned::of(row.as_ref(), Some(&connection)), op, Duration::from_millis(RUN_MS) + ANSWER_GRACE).await {
        Ok(IntegrationResult::Ran(out)) if out.exit_code.is_none() => Err(RunError::Unconfirmed("it was stopped before it ended".into())),
        Ok(IntegrationResult::Ran(out)) => Ok(out),
        Ok(IntegrationResult::Refused { reason }) => Err(RunError::NotRun(reason)),
        Ok(other) => Err(RunError::Unconfirmed(format!("the machine answered something else: {}", kind(&other)))),
        Err(err) => Err(err.into()),
    }
}

/// A promotion or rollback's run held to what its provider says it did,
/// where ending with 0 says too little: Vercel's that skipped it changed
/// nothing, and one queued, rolling out or past its own deadline is not
/// said to be done.
fn confirmed(provider: &str, call: Call, out: IntegrationRunOutput) -> Result<IntegrationRunOutput, RunError> {
    if provider != "vercel" {
        return Ok(out);
    }
    if out.exit_code != Some(0) {
        let late = [&out.stdout, &out.stderr].iter().any(|text| text.contains("exceeded its deadline") || text.contains("didn't finish within --timeout"));
        return if late { Err(RunError::Unconfirmed(error_of(&out))) } else { Ok(out) };
    }
    match parse(provider, call, &[], &out.stdout, &out.stderr, true).vercel {
        Some(VercelSaid::Skipped) => Err(RunError::NotRun("Vercel skipped it".into())),
        Some(VercelSaid::Unsettled) => Err(RunError::Unconfirmed(error_of(&out))),
        _ => Ok(out),
    }
}

/// What a failed run said, on one line.
fn error_of(out: &IntegrationRunOutput) -> String {
    let said = if out.stderr.trim().is_empty() { out.stdout.as_str() } else { out.stderr.as_str() };
    one_line(&super::appdrop::redact(said, None), 200).unwrap_or_else(|| format!("it ended with {}", out.exit_code.map_or_else(|| "no exit code".to_owned(), |c| c.to_string())))
}

/// The Production revision a promotion or rollback leaves: built on the
/// deliverable's head as it is now, from what the run printed and the
/// deploy it put on Production. The caller holds the deliverable's lock.
async fn commit_production(way: &WayIn, deliverable: &DeliverableId, from: &Value, out: &IntegrationRunOutput, rollback: bool) -> Result<(DeliverableRevisionId, Value), String> {
    let provider = word(from, "provider").unwrap_or_default().to_owned();
    let call = if rollback { Call::Rollback } else { Call::Promote };
    let mut parsed = parse(&provider, call, &[], &out.stdout, &out.stderr, true);
    let (id, url, commit_of) = if rollback {
        (word(from, "previous_healthy_deploy_id"), word(from, "previous_healthy_url"), word(from, "previous_healthy_commit"))
    } else {
        (word(from, "deploy_id"), word(from, "url"), word(from, "commit"))
    };
    // A promotion keeps the deploy it put on Production unless the provider
    // said a new one (a Netlify restore, Vercel's own production deploy); a
    // rollback lands on the healthy deploy itself.
    if rollback || parsed.deploy_id.is_none() {
        parsed.deploy_id = id.and_then(safe_id);
    }
    if rollback || parsed.url.is_none() {
        parsed.url = url.and_then(safe_url).or_else(|| word(from, "url").and_then(safe_url));
    }
    parsed.commit = commit_of.and_then(safe_commit);
    parsed.branch = if rollback { None } else { word(from, "branch").and_then(safe_branch) };
    parsed.name = word(from, "name").and_then(safe_name);
    parsed.site_id = word(from, "site_id").and_then(safe_id);
    parsed.project_id = word(from, "project_id").and_then(safe_id);
    parsed.service_name = word(from, "service_name").and_then(safe_id);
    parsed.team_slug = word(from, "team_slug").and_then(safe_id);
    parsed.target_domain = parsed.target_domain.take().or_else(|| word(from, "target_domain").and_then(safe_host));
    let promoted_from = (!rollback).then(|| word(from, "deploy_id").map(str::to_owned)).flatten();
    let rolled_back_to = rollback.then(|| parsed.deploy_id.clone()).flatten();
    let status = if rollback { "rolled_back" } else { "ready" };
    let profile = word(from, "profile").map(str::to_owned);
    let now = way.clock.now();
    let current = find(way, deliverable).await?.ok_or("the deliverable is no longer there")?;
    commit(way, &Actor::Hub, &current, |head, revision| {
        let next = Next { provider: &provider, parsed: &parsed, environment: Env::Production, status, profile: profile.as_deref(), promoted_from: promoted_from.clone(), rolled_back_to: rolled_back_to.clone(), published_at: now };
        snapshot(&next, head, revision)
    })
    .await
}

/// An outward action recorded or updated as `actor`: its id.
async fn outward(way: &WayIn, actor: &Actor, args: Value) -> Option<OutwardActionId> {
    match send(way, actor, "outward.record", args).await {
        Ok(Output::OutwardAction { id, .. }) => Some(id),
        Ok(_) => None,
        Err(err) => {
            eprintln!("pill-hub: a web deploy's outward action was not kept: {err}");
            None
        }
    }
}

/// `integration.web_deploy_rollback`: the owner's one tap that puts the
/// deploy's Production back on its previous healthy deploy. Only from the
/// deliverable's head, held to it until the run and its revision are kept
/// (a second tap waits, then finds a head that rolled back already); its
/// outward action recorded open before the run and settled after it.
pub async fn rollback(way: &WayIn, actor: &Actor, args: &Value) -> Result<Applied, Rejected> {
    owner_only(way, actor, WEB_DEPLOY_ROLLBACK_COMMAND).await?;
    let (first, _, _) = named(way, args).await?;
    let lock = lock_for(&first.id);
    let _held = lock.lock().await;
    // Read again under the lock: what it names must still be the head.
    let (deliverable, revision, snapshot) = named(way, args).await?;
    if deliverable.head_revision.as_ref() != Some(&revision.id) {
        return Err(Rejected::invalid("that deploy is no longer the newest: roll back from the newest one"));
    }
    if word(&snapshot, "environment") != Some("production") {
        return Err(Rejected::invalid("only a Production deploy rolls back"));
    }
    if word(&snapshot, "status") != Some("ready") {
        return Err(Rejected::invalid("only a ready Production deploy rolls back: one that failed or is building never replaced the last"));
    }
    let argv = plan_rollback_argv(&snapshot).map_err(Rejected::invalid)?;
    let provider = word(&snapshot, "provider").unwrap_or_default().to_owned();
    let said = provider_name(&provider).unwrap_or("Web");
    let from = word(&snapshot, "deploy_id").unwrap_or_default().to_owned();
    let to = word(&snapshot, "previous_healthy_deploy_id").unwrap_or_default().to_owned();
    let mut record = json!({
        "kind": "deploy",
        "counterparty": provider_name(&provider).unwrap_or("Web deploy"),
        "summary": one_line(&format!("{said} Production rolling back to {to}"), pill_proto::outward::OUTWARD_SUMMARY_MOST).unwrap_or_default(),
        "references": [deliverable.id.to_string(), from, to.clone()],
        "status": OutwardActionStatus::Open,
    });
    if let Some(project) = &deliverable.project {
        record["project"] = json!(project);
    }
    // Never run with nothing to say it was: what a restart would leave
    // unsaid, and what the owner looks back on.
    let Some(action) = outward(way, actor, record).await else { return Err(Rejected::Failed { error: "could not record the rollback action".into() }) };
    let ran = run_for_owner(way, &provider, word(&snapshot, "profile"), &argv).await;
    let settle = |status: OutwardActionStatus, summary: String| {
        let action = action.clone();
        async move {
            outward(way, actor, json!({ "id": action, "status": status, "summary": one_line(&summary, pill_proto::outward::OUTWARD_SUMMARY_MOST).unwrap_or_default() })).await;
        }
    };
    let out = match ran.and_then(|out| confirmed(&provider, Call::Rollback, out)) {
        Ok(out) if out.exit_code == Some(0) => out,
        Ok(out) => {
            // The provider's own words, never told as the hub's.
            let why = error_of(&out);
            settle(OutwardActionStatus::Cancelled, format!("{said} rollback to {to} failed: {why}")).await;
            return Err(Rejected::Failed { error: format!("{said} refused the rollback: {why}") });
        }
        Err(RunError::NotRun(why)) => {
            settle(OutwardActionStatus::Cancelled, format!("{said} rollback to {to} not run: {why}")).await;
            return Err(Rejected::Failed { error: format!("the rollback did not go through: {why}") });
        }
        Err(RunError::Unconfirmed(why)) => {
            settle(OutwardActionStatus::Cancelled, format!("{said} rollback to {to} not confirmed, check {said}: {why}")).await;
            return Err(Rejected::Failed { error: format!("the rollback may have run, check {said}: {why}") });
        }
    };
    // It ran: Production is back on the healthy deploy whatever the card says.
    let kept = commit_production(way, &deliverable.id, &snapshot, &out, true).await;
    match &kept {
        Ok(_) => settle(OutwardActionStatus::Resolved, format!("{said} Production rolled back to {to}")).await,
        Err(why) => settle(OutwardActionStatus::Resolved, format!("{said} Production rolled back to {to}; card not updated: {why}")).await,
    }
    let (revision, _) = kept.map_err(|error| Rejected::Failed { error: format!("Production rolled back, but the card was not updated: {error}") })?;
    let head = find(way, &deliverable.id).await.ok().flatten().and_then(|d| d.head_revision);
    let seq = way
        .record
        .read({
            let id = revision.clone();
            move |store| Ok(store.find::<DeliverableRevision>(id.as_str())?.map(|r| r.seq))
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    Ok(applied(Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { deliverable: deliverable.id, revision, seq, state: RevisionState::Committed, head_revision: head }, }, way))
}

/// One of the web deploy commands, or none for any other name. Refused,
/// with nothing read or raised, on a hub that does not offer [`FEATURE`].
pub async fn command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<Applied, Rejected>> {
    if matches!(name, WEB_DEPLOY_PROMOTE_ASK_COMMAND | WEB_DEPLOY_ROLLBACK_COMMAND) && !way.offers_feature(FEATURE) {
        return Some(Err(Rejected::invalid(NOT_OFFERED)));
    }
    Some(match name {
        WEB_DEPLOY_PROMOTE_ASK_COMMAND => promote_ask(way, actor, args).await,
        WEB_DEPLOY_ROLLBACK_COMMAND => Box::pin(rollback(way, actor, args)).await,
        _ => return None,
    })
}

// ------------------------------------------------------------ the owner's yes

/// The promotion a yes in Inbox approved, as the record keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Approved {
    pub deliverable: DeliverableId,
    pub revision: Option<DeliverableRevisionId>,
    pub outward: OutwardActionId,
    /// Who said yes.
    pub by: MemberId,
    /// The Production deploy the ask said stood when it was raised.
    pub current_prod: Option<String>,
    /// When the yes was given.
    pub at: Millis,
}

/// The promotion `ask` approves: only the hub's own ask (never one a
/// thread raised), not withdrawn, a deploy pre-flight with `outward_kind:
/// deploy`, answered yes by the member himself, not lapsed, with the outward
/// action its yes recorded. Never a yes a Hive or the owner's assistant gave
/// for him, which the record refuses now but may have kept from before.
pub fn approved(ask: &Ask) -> Option<Approved> {
    let given = ask.part(PROMOTE_PART)?.answer.as_ref()?;
    pill_record::ask_answer_members_own(given)?;
    recorded_yes(ask)
}

/// [`approved`], whoever gave the yes for the member: what [`sweep`] settles
/// (cancelled, never run), so an action such a yes recorded is not left open.
fn recorded_yes(ask: &Ask) -> Option<Approved> {
    if !matches!(ask.raised.by, Actor::Hub) || ask.state == AskState::Withdrawn {
        return None;
    }
    let part = ask.part(PROMOTE_PART)?;
    let PartSpec::PreflightApproval { category: PreflightKind::Deploy, outward_kind: Some(outward_kind), deliverables, facts, outward_action_id: Some(outward), .. } = &part.spec else { return None };
    if outward_kind != "deploy" {
        return None;
    }
    let given = part.answer.as_ref()?;
    if !matches!(given.value, AnswerValue::Yes) || given.lapsed.is_some() {
        return None;
    }
    let by = given.by.clone()?;
    let pinned = deliverables.first()?;
    let current_prod = facts.iter().find(|f| f.label == CURRENT_PROD).map(|f| f.value.clone());
    Some(Approved { deliverable: pinned.deliverable.clone(), revision: pinned.revision.clone(), outward: outward.clone(), by, current_prod, at: given.at })
}

/// Why an approved promotion no longer stands, if it does not: Production
/// moved on since the ask was raised (another deploy, promotion or
/// rollback), or the pinned preview is on Production already.
pub fn superseded(head: Option<&Value>, preview: &Value, current_prod: Option<&str>) -> Option<&'static str> {
    let now = head.and_then(healthy_of).map(|h| h.deploy_id);
    if now.is_some() && now.as_deref() == word(preview, "deploy_id") {
        return Some("the preview is on Production already");
    }
    (now.as_deref() != current_prod).then_some("superseded by a newer Production deploy")
}

/// The asks whose yes was taken up, so one is never acted on twice; kept
/// to [`ACTED_MOST`], the oldest let go first.
fn acted() -> &'static Mutex<std::collections::VecDeque<AskId>> {
    static ACTED: OnceLock<Mutex<std::collections::VecDeque<AskId>>> = OnceLock::new();
    ACTED.get_or_init(Default::default)
}
/// How many acted-on asks are remembered.
const ACTED_MOST: usize = 1024;

/// Takes `ask` up: false when it was taken up already.
fn take_up(ask: &AskId) -> bool {
    let mut acted = acted().lock().unwrap_or_else(PoisonError::into_inner);
    if acted.contains(ask) {
        return false;
    }
    if acted.len() >= ACTED_MOST {
        acted.pop_front();
    }
    acted.push_back(ask.clone());
    true
}

/// Lets `ask` go again: its outward action could not be read.
fn let_go(ask: &AskId) {
    acted().lock().unwrap_or_else(PoisonError::into_inner).retain(|a| a != ask);
}

/// Tells the hub of each answer given in Inbox, so the owner's yes to the
/// hub's own promotion ask puts the preview on Production
/// ([`answered`]). Told by the record's writer, it only hands the ask on.
/// Once, at start, the yeses a hub that stopped never acted on are settled
/// ([`sweep`]): never run on a restart.
pub fn listen(way: &Arc<WayIn>) {
    let started = way.clock.now();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AskId>();
    way.record.subscribe(move |events| {
        for event in events {
            if event.kind == pill_proto::EventKind::AskPartAnswered && event.row.kind == pill_proto::RowKind::Ask && event.detail.get("part").and_then(Value::as_str).is_none_or(|p| p == PROMOTE_PART) {
                if let Ok(ask) = event.row.id.parse::<AskId>() {
                    let _ = tx.send(ask);
                }
            }
        }
    });
    let weak = Arc::downgrade(way);
    tokio::spawn(async move {
        if let Some(way) = weak.upgrade() {
            sweep(&way, started).await;
        }
        while let Some(ask) = rx.recv().await {
            let Some(way) = weak.upgrade() else { return };
            tokio::spawn(async move { answered(&way, &ask).await });
        }
    });
}

/// The outward action `id` stands at, read from the record.
async fn outward_status(way: &WayIn, id: &OutwardActionId) -> Result<Option<OutwardActionStatus>, String> {
    let id = id.clone();
    way.record.read(move |store| Ok(store.find::<pill_proto::OutwardAction>(id.as_str())?.map(|a| a.status))).await.map_err(|err| err.to_string())
}

/// Settles an approved promotion's outward action as the hub.
async fn settle(way: &WayIn, id: &OutwardActionId, status: OutwardActionStatus, summary: &str) {
    outward(way, &Actor::Hub, json!({ "id": id, "status": status, "summary": one_line(summary, pill_proto::outward::OUTWARD_SUMMARY_MOST).unwrap_or_default() })).await;
}

/// What a hub that stopped left open before `before` (a hub start): the
/// yeses to the hub's own promotion asks of a web deploy, and the owner's
/// rollbacks of one ([`rollback`]). Each is settled cancelled, never run.
pub async fn sweep(way: &WayIn, before: Millis) {
    let found = way
        .record
        .read(move |store| {
            let releases: HashSet<DeliverableId> = store.all::<Deliverable>()?.into_iter().filter(|d| web_release(d).is_some()).map(|d| d.id).collect();
            if releases.is_empty() {
                return Ok(Vec::new());
            }
            let open: HashMap<OutwardActionId, pill_proto::OutwardAction> = store.all::<pill_proto::OutwardAction>()?.into_iter().filter(|a| a.kind == "deploy" && a.status == OutwardActionStatus::Open).map(|a| (a.id.clone(), a)).collect();
            let mut out: Vec<(OutwardActionId, &'static str)> = Vec::new();
            for ask in store.all::<Ask>()? {
                let Some(approved) = recorded_yes(&ask) else { continue };
                if approved.at < before && releases.contains(&approved.deliverable) && open.contains_key(&approved.outward) {
                    out.push((approved.outward, "Hub restarted while promotion was pending or in flight; check the provider and ask again"));
                }
            }
            for action in open.into_values() {
                // As `rollback` records one: no thread's, its release first. A
                // thread's own record of a deploy is that thread's to settle.
                let release = action.references.first().and_then(|r| r.parse::<DeliverableId>().ok()).is_some_and(|id| releases.contains(&id));
                if action.thread.is_none() && action.created_at < before && release && !out.iter().any(|(id, _)| *id == action.id) {
                    out.push((action.id, "Hub restarted while rollback was in flight; check the provider"));
                }
            }
            Ok(out)
        })
        .await
        .unwrap_or_default();
    for (id, summary) in found {
        settle(way, &id, OutwardActionStatus::Cancelled, summary).await;
    }
}

/// An answer given in Inbox on `ask`: the owner's yes to the hub's own
/// promotion ask of a web deploy runs the promotion once, keeps its
/// Production revision and settles the outward action its yes recorded.
/// Anything else is left.
pub async fn answered(way: &WayIn, ask: &AskId) {
    let id = ask.clone();
    let Ok(Some(row)) = way.record.read(move |store| store.find::<Ask>(id.as_str())).await else { return };
    let Some(approved) = approved(&row) else { return };
    // Only a web deploy's release: never another deliverable a deploy ask pinned.
    match find(way, &approved.deliverable).await {
        Ok(Some(d)) if web_release(&d).is_some() => {}
        _ => return,
    }
    if !take_up(ask) {
        return;
    }
    // A yes already settled (a hub that restarted mid-way) is never run again.
    match outward_status(way, &approved.outward).await {
        Ok(Some(OutwardActionStatus::Open)) => {}
        Ok(_) => return,
        Err(_) => {
            let_go(ask);
            return;
        }
    }
    // An ask raised while the hub offered web deploys, answered once it does
    // not: nothing runs, and its action is never left open.
    if !way.offers_feature(FEATURE) {
        return settle(way, &approved.outward, OutwardActionStatus::Cancelled, &format!("Promotion not run: {NOT_OFFERED}")).await;
    }
    // The owner's yes alone, whoever the ask reached: read as it stands now,
    // so one whose owner was revoked since runs nothing either.
    let by = Actor::Member { member: approved.by.clone() };
    match way.record.read(move |store| super::is_owner(store, &by)).await {
        Ok(true) => {}
        Ok(false) => return settle(way, &approved.outward, OutwardActionStatus::Cancelled, "Only the workspace owner can approve Production promotion").await,
        Err(_) => {
            let_go(ask);
            return;
        }
    }
    let (status, summary) = match Box::pin(promote(way, &approved)).await {
        Promoted::Done(to) => (OutwardActionStatus::Resolved, format!("Promoted to Production at {to}")),
        Promoted::CardNotKept(why) => (OutwardActionStatus::Resolved, format!("Promoted; card not updated: {why}")),
        Promoted::NotRun(why) => {
            eprintln!("pill-hub: a web deploy approved in Inbox was not promoted: {why}");
            (OutwardActionStatus::Cancelled, format!("Promotion not run: {why}"))
        }
        Promoted::Failed(why) => {
            eprintln!("pill-hub: a web deploy approved in Inbox was not promoted: {why}");
            (OutwardActionStatus::Cancelled, format!("Promotion failed: {why}"))
        }
        Promoted::Unconfirmed(why) => {
            eprintln!("pill-hub: a web deploy approved in Inbox was not confirmed promoted: {why}");
            (OutwardActionStatus::Cancelled, format!("Promotion not confirmed, check the provider: {why}"))
        }
        Promoted::BuildFailed(why) => (OutwardActionStatus::Cancelled, format!("Production build failed: {why}")),
        Promoted::Building(why) => (OutwardActionStatus::Cancelled, format!("Production build still running; check Vercel: {why}")),
    };
    settle(way, &approved.outward, status, &summary).await;
}

/// How an approved promotion ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Promoted {
    /// On Production, its card kept: its address there.
    Done(String),
    /// On Production (the CLI ended with 0), but its card was not kept.
    CardNotKept(String),
    /// Not run: the preview no longer stands, or nothing could run it.
    NotRun(String),
    /// Run, and the provider refused it.
    Failed(String),
    /// Sent, and never answered: it may be on Production.
    Unconfirmed(String),
    /// Vercel's new Production build failed: Production is as it was.
    BuildFailed(String),
    /// Vercel's new Production build was not seen to end.
    Building(String),
}

/// The releases a promotion is going on for, so two never run at once: a
/// Vercel build is waited on without the deliverable's lock, which a deploy
/// the thread runs meanwhile needs to be kept.
fn going() -> &'static Mutex<HashSet<DeliverableId>> {
    static GOING: OnceLock<Mutex<HashSet<DeliverableId>>> = OnceLock::new();
    GOING.get_or_init(Default::default)
}

/// One promotion going on, until it is dropped.
struct Going(DeliverableId);

impl Going {
    fn begin(deliverable: &DeliverableId) -> Option<Going> {
        going().lock().unwrap_or_else(PoisonError::into_inner).insert(deliverable.clone()).then(|| Going(deliverable.clone()))
    }

    fn on(deliverable: &DeliverableId) -> bool {
        going().lock().unwrap_or_else(PoisonError::into_inner).contains(deliverable)
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        going().lock().unwrap_or_else(PoisonError::into_inner).remove(&self.0);
    }
}

/// The approved preview put on Production, held to the deliverable's lock
/// from the check that Production has not moved on to the revision kept.
/// Vercel's is a new build: kept as `building` under that lock, then
/// followed to its end without it ([`follow_build`]).
async fn promote(way: &WayIn, approved: &Approved) -> Promoted {
    let lock = lock_for(&approved.deliverable);
    let held = lock.lock().await;
    let Some(_going) = Going::begin(&approved.deliverable) else { return Promoted::NotRun("another promotion of it is still building".into()) };
    let deliverable = match find(way, &approved.deliverable).await {
        Ok(Some(d)) => d,
        Ok(None) => return Promoted::NotRun("the deploy's deliverable is gone".into()),
        Err(why) => return Promoted::NotRun(why),
    };
    let Some(revision) = approved.revision.clone().or_else(|| deliverable.head_revision.clone()) else { return Promoted::NotRun("the deploy has no revision".into()) };
    let preview = match snapshot_at(way, &deliverable, &revision).await {
        Ok(Some((_, s))) => s,
        Ok(None) => return Promoted::NotRun("the approved revision is not a web deploy".into()),
        Err(why) => return Promoted::NotRun(why),
    };
    if word(&preview, "status") != Some("ready") || word(&preview, "environment") == Some("production") {
        return Promoted::NotRun("the approved deploy is no ready preview".into());
    }
    let head = head_of(way, &deliverable).await;
    if let Some(why) = superseded(head.as_ref(), &preview, approved.current_prod.as_deref()) {
        return Promoted::NotRun(why.into());
    }
    let argv = match plan_promote_argv(&preview) {
        Ok(argv) => argv,
        Err(why) => return Promoted::NotRun(why),
    };
    let provider = word(&preview, "provider").unwrap_or_default().to_owned();
    let ran = run_for_owner(way, &provider, word(&preview, "profile"), &argv).await;
    let out = match ran.and_then(|out| confirmed(&provider, Call::Promote, out)) {
        Ok(out) => out,
        Err(RunError::NotRun(why)) => return Promoted::NotRun(why),
        Err(RunError::Unconfirmed(why)) => return Promoted::Unconfirmed(why),
    };
    if out.exit_code != Some(0) {
        return Promoted::Failed(error_of(&out));
    }
    let begun = parse(&provider, Call::Promote, &[], &out.stdout, &out.stderr, true);
    if begun.vercel == Some(VercelSaid::Building) {
        // The card says it is building from now: what a hub that stops
        // meanwhile leaves is true. One not kept is tried again at its end.
        if let Err(why) = commit_build(way, &deliverable.id, &preview, &begun, "building").await {
            eprintln!("pill-hub: a Production build begun was not kept on its card: {why}");
        }
        drop(held);
        return follow_build(way, approved, &preview, &begun).await;
    }
    match commit_production(way, &deliverable.id, &preview, &out, false).await {
        Ok((_, kept)) => Promoted::Done(word(&kept, "url").unwrap_or_default().to_owned()),
        Err(why) => Promoted::CardNotKept(why),
    }
}

/// How long `vercel inspect --wait` waits for a Production build to end: a
/// minute within [`RUN_MS`], so it says so itself rather than be stopped.
const BUILD_WAIT: &str = "--timeout=9m";

/// The command line that waits for the deploy `begun` names to end, under
/// the team of the preview it was built from.
fn plan_inspect_argv(preview: &Value, begun: &Parsed) -> Result<Vec<String>, String> {
    let target = begun.inspect_url.as_deref().and_then(safe_url).or_else(|| begun.deploy_id.as_deref().and_then(safe_id)).ok_or("Vercel named no new deploy")?;
    Ok([vec!["inspect".to_owned(), arg(&target, "deploy")?, "--wait".to_owned(), BUILD_WAIT.to_owned(), "--json".to_owned()], vercel_scope(preview)?].concat())
}

/// How a Production build stood when it was last looked at.
#[derive(Clone, Debug, PartialEq)]
enum Built {
    /// Production serves it: the new deploy, with its own address.
    Ready(Box<Parsed>),
    /// It ended without one, and why.
    Failed(Box<Parsed>, String),
    /// Not seen to end, and why.
    Running(String),
}

/// What `vercel inspect --wait` says of the build `begun`: read from its
/// JSON, from the head of one cut short (its first fields are the ones
/// read), or from its table of a CLI that prints no JSON. Ready only when
/// it says so, of that deploy, on Production, at an address that is not the
/// preview's; failed only when it says so (its exit code does not: a
/// blocked build ends with 0, a wait given up and a lost line with 1).
fn built(preview: &Value, begun: &Parsed, out: &IntegrationRunOutput) -> Built {
    let both = format!("{}\n{}", out.stdout, out.stderr);
    let json = json_object(&out.stdout);
    let said = |key: &str| -> Option<String> {
        if let Some(map) = &json {
            return text_in(map, &[key]).map(str::to_owned);
        }
        // `  "readyState": "READY",` at the top level of a JSON cut short.
        let field = format!("  \"{key}\": \"");
        out.stdout.lines().find_map(|line| line.strip_prefix(&field)).and_then(|rest| rest.split('"').next()).map(str::to_owned)
    };
    // `    status	● Ready`, in the table.
    let row = |key: &str| -> Option<String> {
        both.lines().find_map(|line| {
            let (first, rest) = line.trim().split_once(char::is_whitespace)?;
            (first == key).then(|| rest.trim().trim_start_matches(|c: char| !c.is_ascii_alphanumeric()).to_owned()).filter(|v| !v.is_empty())
        })
    };
    let id = said("id").or_else(|| row("id")).as_deref().and_then(vercel_id);
    let status = said("readyState").or_else(|| said("status")).or_else(|| row("status")).as_deref().and_then(status_of);
    let target = said("target").or_else(|| row("target"));
    let url = said("url").or_else(|| row("url")).and_then(|u| if u.contains("://") { safe_url(&u) } else { safe_url(&format!("https://{u}")) }).filter(|u| !dashboard(u));
    let mut now = Parsed { deploy_id: begun.deploy_id.clone(), inspect_url: begun.inspect_url.clone(), url, ..Parsed::default() };
    if let Some(map) = &json {
        // The domain people open: the app's own before Vercel's.
        let names: Vec<String> = ["aliases", "alias"].iter().find_map(|k| map.get(*k).and_then(Value::as_array)).map(|all| all.iter().filter_map(Value::as_str).filter_map(safe_host).collect()).unwrap_or_default();
        now.target_domain = names.iter().find(|n| !n.ends_with(".vercel.app")).or(names.first()).cloned();
        now.build_duration_ms = map.get("duration").and_then(|d| d.get("timeToReady")).and_then(Value::as_u64);
    }
    let why = |fallback: &str| said("readyStateReason").or_else(|| row("reason")).and_then(|r| one_line(&super::appdrop::redact(&r, None), 160)).unwrap_or_else(|| fallback.to_owned());
    if id.is_some() && begun.deploy_id.is_some() && id != begun.deploy_id {
        return Built::Running("Vercel answered for another deploy".into());
    }
    match status {
        Some("ready") if out.exit_code == Some(0) => {
            if target.as_deref().is_some_and(|t| Env::named(t) != Env::Production) {
                return Built::Running("Vercel says it is not on Production".into());
            }
            match &now.url {
                Some(url) if Some(url.as_str()) != word(preview, "url") => Built::Ready(Box::new(now)),
                _ => Built::Running("Vercel gave no address of its own".into()),
            }
        }
        Some("failed" | "canceled") => {
            let said = if status == Some("canceled") { why("canceled") } else { why("see Vercel for its log") };
            Built::Failed(Box::new(now), said)
        }
        Some("building" | "queued") => Built::Running("not finished in 9 minutes".into()),
        _ => Built::Running(error_of(out)),
    }
}

/// A Production build Vercel began, waited for on the machine, profile and
/// team that began it. The deliverable's lock is taken again only to keep
/// what it came to, and only while Production is still the one the yes was
/// given over: a deploy put on it meanwhile stands.
async fn follow_build(way: &WayIn, approved: &Approved, preview: &Value, begun: &Parsed) -> Promoted {
    let argv = match plan_inspect_argv(preview, begun) {
        Ok(argv) => argv,
        Err(why) => return Promoted::Building(why),
    };
    let built = match run_for_owner(way, "vercel", word(preview, "profile"), &argv).await {
        Ok(out) => built(preview, begun, &out),
        Err(RunError::NotRun(why) | RunError::Unconfirmed(why)) => Built::Running(why),
    };
    let (now, status) = match &built {
        Built::Ready(now) => (now, "ready"),
        Built::Failed(now, _) => (now, "failed"),
        // Its card says it is building already.
        Built::Running(why) => return Promoted::Building(why.clone()),
    };
    let lock = lock_for(&approved.deliverable);
    let _held = lock.lock().await;
    let kept = match find(way, &approved.deliverable).await {
        Ok(Some(d)) => {
            let stands = head_of(way, &d).await.as_ref().and_then(healthy_of).map(|h| h.deploy_id);
            if stands == approved.current_prod {
                commit_build(way, &d.id, preview, now, status).await
            } else {
                Err("a newer Production deploy is on it".into())
            }
        }
        Ok(None) => Err("the deliverable is no longer there".into()),
        Err(why) => Err(why),
    };
    match (built, kept) {
        (Built::Failed(_, why), _) => Promoted::BuildFailed(why),
        (_, Ok((_, kept))) => Promoted::Done(word(&kept, "url").unwrap_or_default().to_owned()),
        (_, Err(why)) => Promoted::CardNotKept(why),
    }
}

/// The revision of a Production build Vercel made from `preview`: the new
/// deploy's own id and address (its page on Vercel until it has one), never
/// the preview's, which only says where it came from.
async fn commit_build(way: &WayIn, deliverable: &DeliverableId, preview: &Value, build: &Parsed, status: &'static str) -> Result<(DeliverableRevisionId, Value), String> {
    let parsed = Parsed {
        deploy_id: build.deploy_id.clone(),
        url: build.url.clone().or_else(|| build.inspect_url.clone()),
        target_domain: build.target_domain.clone(),
        build_duration_ms: build.build_duration_ms,
        name: word(preview, "name").and_then(safe_name),
        commit: word(preview, "commit").and_then(safe_commit),
        branch: word(preview, "branch").and_then(safe_branch),
        project_id: word(preview, "project_id").and_then(safe_id),
        team_slug: word(preview, "team_slug").and_then(safe_id),
        ..Parsed::default()
    };
    let (from, profile, now) = (word(preview, "deploy_id").map(str::to_owned), word(preview, "profile").map(str::to_owned), way.clock.now());
    let current = find(way, deliverable).await?.ok_or("the deliverable is no longer there")?;
    commit(way, &Actor::Hub, &current, |head, revision| {
        let next = Next { provider: "vercel", parsed: &parsed, environment: Env::Production, status, profile: profile.as_deref(), promoted_from: from.clone(), rolled_back_to: None, published_at: now };
        snapshot(&next, head, revision)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    /// A deploy's run is unconfirmed only where it may have been sent: never
    /// where its machine was away before it was queued, or may not be sent
    /// it, nor where what a removed profile left could not be wiped first,
    /// its machine silent then or not.
    #[test]
    fn a_run_never_sent_is_not_unconfirmed() {
        let why = || "Studio is away".to_owned();
        for (err, ended) in [
            (IntegrationCallError::Transport(why()), RunError::Unconfirmed(why())),
            (IntegrationCallError::NotSent { why: why(), transport: true }, RunError::NotRun(why())),
            (IntegrationCallError::NotSent { why: why(), transport: false }, RunError::NotRun(why())),
            (IntegrationCallError::Other(why()), RunError::NotRun(why())),
        ] {
            assert_eq!(RunError::from(err.clone()), ended, "{err:?}");
        }
    }

    #[test]
    fn web_deploy_classifies_each_providers_deploys_and_never_a_read() {
        assert_eq!(classify("vercel", &argv(&["deploy"])), Some(Call::Deploy(Env::Preview)));
        assert_eq!(classify("vercel", &argv(&["deploy", "--prod"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("vercel", &argv(&["--prod"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("vercel", &argv(&[])), Some(Call::Deploy(Env::Preview)));
        assert_eq!(classify("vercel", &argv(&["--scope", "team", "deploy", "--target=staging"])), Some(Call::Deploy(Env::Staging)));
        assert_eq!(classify("vercel", &argv(&["promote", "https://a-1.vercel.app", "--yes"])), Some(Call::Promote));
        assert_eq!(classify("vercel", &argv(&["rollback", "https://a-0.vercel.app"])), Some(Call::Rollback));
        for read in [&["list", "--json"][..], &["logs", "https://a.vercel.app"], &["whoami"], &["inspect", "x"], &["promote", "status"], &["rollback", "status"], &["deploy", "--help"], &["env", "ls"]] {
            assert_eq!(classify("vercel", &argv(read)), None, "{read:?}");
        }
        assert_eq!(classify("netlify", &argv(&["deploy", "--json", "--site", "s1", "--dir", "/b"])), Some(Call::Deploy(Env::Preview)));
        assert_eq!(classify("netlify", &argv(&["deploy", "--prod", "--json"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("netlify", &argv(&["api", "restoreSiteDeploy", "--data", "{}"])), Some(Call::Restore));
        assert_eq!(classify("netlify", &argv(&["api", "listSiteDeploys"])), None);
        assert_eq!(classify("netlify", &argv(&["status"])), None);
        assert_eq!(classify("cloudflare", &argv(&["deploy"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("cloudflare", &argv(&["workers", "versions", "upload"])), Some(Call::Deploy(Env::Preview)));
        assert_eq!(classify("cloudflare", &argv(&["pages", "deploy", "dist", "--branch", "feature-x"])), Some(Call::Deploy(Env::Preview)));
        assert_eq!(classify("cloudflare", &argv(&["workers", "list"])), None);
        // Only shown, or run on the machine alone: nothing was deployed.
        for call in [&["deploy", "--dry-run"][..], &["--dry-run=true", "deploy"], &["pages", "deploy", "dist", "--dry-run"], &["workers", "deployments", "create", "--dry-run"], &["workers", "rollback", "--dry-run"], &["deploy", "--local"]] {
            assert_eq!(classify("cloudflare", &argv(call)), None, "{call:?}");
        }
        assert_eq!(classify("cloudflare", &argv(&["deploy", "--dry-run=false"])), Some(Call::Deploy(Env::Production)), "switched off: a real deploy");
        assert_eq!(classify("vercel", &argv(&["--dry-run"])), None);
        assert_eq!(classify("vercel", &argv(&["deploy", "--local-config", "vercel.json"])), Some(Call::Deploy(Env::Preview)), "another flag that begins alike");
        assert_eq!(classify("railway", &argv(&["up", "--detach", "--service", "web"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("railway", &argv(&["up", "-e", "staging"])), Some(Call::Deploy(Env::Staging)));
        assert_eq!(classify("railway", &argv(&["logs", "--build"])), None);
        assert_eq!(classify("flyctl", &argv(&["deploy", "-a", "app"])), Some(Call::Deploy(Env::Production)));
        assert_eq!(classify("flyctl", &argv(&["status", "-a", "app"])), None);
        assert_eq!(classify("github", &argv(&["deploy"])), None);
    }

    #[test]
    fn web_deploy_urls_are_https_names_with_no_credentials_and_no_private_hosts() {
        assert_eq!(safe_url("https://Pill-Site-abc.vercel.app/x?y#z").as_deref(), Some("https://pill-site-abc.vercel.app/x?y#z"));
        assert_eq!(safe_url("https://pill.dev:8443/").as_deref(), Some("https://pill.dev:8443/"));
        assert_eq!(safe_url("https://beef.cafe/").as_deref(), Some("https://beef.cafe/"), "a name of hex letters is still a name");
        for bad in [
            "http://pill.dev",
            "https://user:pw@pill.dev",
            "https://localhost/",
            "https://127.0.0.1/",
            "https://10.0.0.8/",
            "https://169.254.169.254/latest",
            "https://[::1]/",
            "https://0x7f000001/",
            "https://0x7f.0x0.0x0.0x1/",
            "https://127.1/",
            "https://metadata.google.internal/",
            "https://svc.internal/",
            "https://printer.local/",
            "https://pill.dev/\u{7}",
            "https://pill.dev/ a",
            "javascript:alert(1)",
            "https://pill.dev:99999/",
            "https://nodot/",
        ] {
            assert_eq!(safe_url(bad), None, "{bad}");
        }
        assert!(safe_url(&format!("https://pill.dev/{}", "a".repeat(URL_MOST))).is_none());
        assert_eq!(safe_id("-rf"), None);
        assert_eq!(safe_id("dpl_123"), Some("dpl_123".into()));
        assert_eq!(safe_branch("feature/x"), Some("feature/x".into()));
        assert_eq!(safe_branch("../x"), None);
        assert_eq!(safe_commit("ABCDEF1"), Some("abcdef1".into()));
        assert_eq!(safe_commit("xyz1234"), None);
    }

    #[test]
    fn web_deploy_reads_vercel_text_and_netlify_json() {
        let stderr = "Vercel CLI 50.1.0\n🔍  Inspect: https://vercel.com/pill/pill-site/7Hk2mQx [2s]\n✅  Preview: https://pill-site-git-feat-pill.vercel.app [41s]\nWarning: Node.js 18 is deprecated\n";
        let stdout = "https://pill-site-abc123-pill.vercel.app\n";
        let p = parse("vercel", Call::Deploy(Env::Preview), &argv(&["deploy"]), stdout, stderr, true);
        assert_eq!(p.deploy_id.as_deref(), Some("dpl_7Hk2mQx"), "as Vercel takes it: its link leaves out the prefix");
        assert_eq!(p.name.as_deref(), Some("pill-site"));
        assert_eq!(p.url.as_deref(), Some("https://pill-site-git-feat-pill.vercel.app"));
        assert_eq!(p.environment, Some(Env::Preview));
        assert_eq!(p.status, Some("ready"));
        assert_eq!(p.build_duration_ms, Some(41_000));
        assert_eq!(p.warnings, vec!["Node.js 18 is deprecated".to_owned()]);

        let json = r#"{"site_id":"3b1c","site_name":"pill-docs","deploy_id":"65f0aa11bb22cc33dd44ee55","deploy_url":"https://65f0aa11bb22cc33dd44ee55--pill-docs.netlify.app","logs":"https://app.netlify.com/projects/pill-docs/deploys/65f0aa11bb22cc33dd44ee55"}"#;
        let p = parse("netlify", Call::Deploy(Env::Preview), &argv(&["deploy", "--json"]), json, "", true);
        assert_eq!((p.deploy_id.as_deref(), p.site_id.as_deref(), p.name.as_deref()), (Some("65f0aa11bb22cc33dd44ee55"), Some("3b1c"), Some("pill-docs")));
        assert_eq!(p.url.as_deref(), Some("https://65f0aa11bb22cc33dd44ee55--pill-docs.netlify.app"));
        let prod = r#"{"site_id":"3b1c","site_name":"pill-docs","deploy_id":"65f0aa11bb22cc33dd44ee56","deploy_url":"https://65f0aa11bb22cc33dd44ee56--pill-docs.netlify.app","url":"https://docs.pill.dev"}"#;
        let p = parse("netlify", Call::Deploy(Env::Production), &argv(&["deploy", "--prod", "--json"]), prod, "", true);
        assert_eq!((p.url.as_deref(), p.target_domain.as_deref()), (Some("https://docs.pill.dev"), Some("docs.pill.dev")));
    }

    #[test]
    fn web_deploy_reads_cloudflare_railway_and_flyio() {
        let out = "Uploaded pill-api (2.1 sec)\nWorker Startup Time: 12 ms\nVersion Preview URL: https://3a9f1c2e-pill-api.pill.workers.dev\nWorker Version ID: 3a9f1c2e-1111-2222-3333-444455556666\n";
        let p = parse("cloudflare", Call::Deploy(Env::Preview), &argv(&["workers", "versions", "upload", "--name", "pill-api"]), out, "", true);
        assert_eq!((p.name.as_deref(), p.target_kind), (Some("pill-api"), Some("worker")));
        assert_eq!(p.deploy_id.as_deref(), Some("3a9f1c2e-1111-2222-3333-444455556666"));
        assert_eq!(p.url.as_deref(), Some("https://3a9f1c2e-pill-api.pill.workers.dev"));

        let out = "Indexing...\nBuild Logs: https://railway.com/project/11111111-2222-3333-4444-555555555555/service/66666666-7777-8888-9999-000000000000?id=aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee&\n";
        let p = parse("railway", Call::Deploy(Env::Production), &argv(&["up", "--detach", "--service", "web"]), out, "", true);
        assert_eq!(p.deploy_id.as_deref(), Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"));
        assert_eq!((p.name.as_deref(), p.status), (Some("web"), Some("building")));

        let out = "==> Building image\nimage: registry.fly.io/pill-edge:deployment-01JABCDEF\nVisit your newly deployed app at https://pill-edge.fly.dev/\n";
        let p = parse("flyctl", Call::Deploy(Env::Production), &argv(&["deploy", "-a", "pill-edge"]), out, "", true);
        assert_eq!((p.deploy_id.as_deref(), p.image_ref.as_deref()), (Some("deployment-01JABCDEF"), Some("registry.fly.io/pill-edge:deployment-01JABCDEF")));
        assert_eq!(p.url.as_deref(), Some("https://pill-edge.fly.dev/"));
    }

    fn parsed(id: &str, url: &str) -> Parsed {
        Parsed { deploy_id: Some(id.into()), url: Some(url.into()), name: Some("pill-site".into()), commit: Some("abcdef1".into()), ..Parsed::default() }
    }

    #[test]
    fn web_deploy_snapshots_carry_the_last_healthy_production_deploy() {
        let p1 = parsed("dpl1", "https://pill-site-1.vercel.app");
        let prod = snapshot(&Next { provider: "vercel", parsed: &p1, environment: Env::Production, status: "ready", profile: Some("default"), promoted_from: None, rolled_back_to: None, published_at: 1 }, None, 1).unwrap();
        assert_eq!(prod["can_rollback"], false, "nothing to go back to");
        let p2 = parsed("dpl2", "https://pill-site-2.vercel.app");
        let preview = snapshot(&Next { provider: "vercel", parsed: &p2, environment: Env::Preview, status: "ready", profile: None, promoted_from: None, rolled_back_to: None, published_at: 2 }, Some(&prod), 2).unwrap();
        assert_eq!(preview["previous_healthy_deploy_id"], "dpl1");
        assert_eq!(preview["can_promote"], true);
        assert_eq!(preview["revision"], 2);
        let failed = snapshot(&Next { provider: "vercel", parsed: &parsed("dpl3", "https://pill-site-3.vercel.app"), environment: Env::Production, status: "failed", profile: None, promoted_from: None, rolled_back_to: None, published_at: 3 }, Some(&preview), 3).unwrap();
        assert_eq!(failed["previous_healthy_deploy_id"], "dpl1", "a failed deploy keeps the healthy one under it");
        // One that failed or still builds never replaced the healthy deploy: nothing to roll back, on either provider.
        for provider in ["vercel", "netlify"] {
            for status in ["failed", "building"] {
                let p = Parsed { site_id: Some("3b1c".into()), ..parsed("dpl3", "https://pill-site-3.example.dev") };
                let made = snapshot(&Next { provider, parsed: &p, environment: Env::Production, status, profile: None, promoted_from: None, rolled_back_to: None, published_at: 3 }, Some(&prod), 2).unwrap();
                assert_eq!((made["can_rollback"].as_bool(), made["can_promote"].as_bool(), made["previous_healthy_deploy_id"].as_str()), (Some(false), Some(false), Some("dpl1")), "{provider} {status}");
                let ready = snapshot(&Next { provider, parsed: &Parsed { site_id: Some("3b1c".into()), ..parsed("dpl4", "https://pill-site-4.example.dev") }, environment: Env::Production, status: "ready", profile: None, promoted_from: None, rolled_back_to: None, published_at: 4 }, Some(&made), 3).unwrap();
                assert_eq!((ready["can_rollback"].as_bool(), ready["previous_healthy_deploy_id"].as_str()), (Some(true), Some("dpl1")), "{provider}: the next ready one goes back past it");
            }
        }
        assert_eq!(failed["can_rollback"], false);
        assert_eq!(failed["can_promote"], false);
        let promoted = snapshot(&Next { provider: "vercel", parsed: &p2, environment: Env::Production, status: "ready", profile: None, promoted_from: Some("dpl2".into()), rolled_back_to: None, published_at: 4 }, Some(&failed), 4).unwrap();
        assert_eq!((promoted["previous_healthy_deploy_id"].as_str(), promoted["promoted_from_deploy_id"].as_str()), (Some("dpl1"), Some("dpl2")));
        assert_eq!(plan_rollback_argv(&promoted).unwrap(), argv(&["rollback", "https://pill-site-1.vercel.app", "--yes"]));
        let back = snapshot(&Next { provider: "vercel", parsed: &p1, environment: Env::Production, status: "rolled_back", profile: None, promoted_from: None, rolled_back_to: Some("dpl1".into()), published_at: 5 }, Some(&promoted), 5).unwrap();
        assert_eq!((back["can_rollback"].as_bool(), back["previous_healthy_deploy_id"].is_null()), (Some(false), true));
        assert!(read_snapshot(&serde_json::to_vec(&back).unwrap()).is_some());
        // P1-1: the deploy a rollback put back is Production's healthy one, so the next deploy can go back to it.
        assert_eq!(healthy_of(&back).map(|h| h.deploy_id), Some("dpl1".into()));
        let next = snapshot(&Next { provider: "vercel", parsed: &parsed("dpl4", "https://pill-site-4.vercel.app"), environment: Env::Production, status: "ready", profile: None, promoted_from: None, rolled_back_to: None, published_at: 6 }, Some(&back), 6).unwrap();
        assert_eq!((next["previous_healthy_deploy_id"].as_str(), next["can_rollback"].as_bool()), (Some("dpl1"), Some(true)));
        let preview_after = snapshot(&Next { provider: "vercel", parsed: &parsed("dpl5", "https://pill-site-5.vercel.app"), environment: Env::Preview, status: "ready", profile: None, promoted_from: None, rolled_back_to: None, published_at: 7 }, Some(&back), 7).unwrap();
        assert_eq!(preview_after["previous_healthy_deploy_id"], "dpl1");
        assert_eq!(snapshot(&Next { provider: "vercel", parsed: &Parsed::default(), environment: Env::Preview, status: "ready", profile: None, promoted_from: None, rolled_back_to: None, published_at: 6 }, None, 1), None);
    }

    #[test]
    fn web_deploy_plans_never_put_a_flag_or_control_character_on_a_command_line() {
        let base = json!({ "provider": "vercel", "deploy_id": "dpl2", "url": "https://pill-site-2.vercel.app", "environment": "preview", "status": "ready" });
        assert_eq!(plan_promote_argv(&base).unwrap(), argv(&["promote", "https://pill-site-2.vercel.app", "--yes"]));
        let mut evil = base.clone();
        evil["url"] = json!("--token=x");
        evil["deploy_id"] = json!("--token");
        assert!(plan_promote_argv(&evil).is_err());
        let netlify = json!({ "provider": "netlify", "deploy_id": "65f0", "site_id": "3b1c", "url": "https://x--s.netlify.app", "environment": "preview", "status": "ready", "previous_healthy_deploy_id": "65ef" });
        let planned = plan_promote_argv(&netlify).unwrap();
        assert_eq!(&planned[..3], &argv(&["api", "restoreSiteDeploy", "--data"])[..]);
        assert_eq!(serde_json::from_str::<Value>(&planned[3]).unwrap(), json!({ "site_id": "3b1c", "deploy_id": "65f0" }));
        let mut no_site = netlify.clone();
        no_site["site_id"] = json!("-x");
        assert!(plan_promote_argv(&no_site).is_err());
        // P2-6: Cloudflare's and Fly.io's mutation flags are unproven: neither promoted nor rolled back from Pill.
        let worker = json!({ "provider": "cloudflare", "target_kind": "worker", "name": "pill-api", "deploy_id": "3a9f", "url": "https://pill-api.pill.workers.dev", "environment": "preview", "status": "ready", "previous_healthy_deploy_id": "29e1" });
        assert!(plan_promote_argv(&worker).is_err() && plan_rollback_argv(&worker).is_err() && !promotable(&worker));
        // Vercel under the team it deployed to.
        let mut scoped = base.clone();
        scoped["team_slug"] = json!("pill-tech");
        assert_eq!(plan_promote_argv(&scoped).unwrap(), argv(&["promote", "https://pill-site-2.vercel.app", "--yes", "--scope", "pill-tech"]));
        scoped["team_slug"] = json!("--token");
        assert!(plan_promote_argv(&scoped).is_err(), "a team that reads as a flag is never put on a line");
        let pages = json!({ "provider": "cloudflare", "target_kind": "pages", "name": "site", "deploy_id": "ab12", "url": "https://ab12.site.pages.dev", "environment": "preview", "status": "ready" });
        assert!(!promotable(&pages));
        let fly = json!({ "provider": "flyctl", "project_id": "pill-edge", "name": "pill-edge", "deploy_id": "deployment-02", "url": "https://pill-edge.fly.dev/", "environment": "production", "status": "ready", "previous_healthy_deploy_id": "deployment-01" });
        assert!(plan_rollback_argv(&fly).is_err() && !rollbackable(&fly));
        assert!(!promotable(&json!({ "provider": "railway", "deploy_id": "a", "url": "https://a.up.railway.app", "environment": "staging", "status": "ready" })));
    }

    #[test]
    fn web_deploy_only_the_hubs_own_yes_approves_a_promotion() {
        let deliverable: DeliverableId = "del_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let mut ask: Ask = serde_json::from_value(json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "title": PROMOTE_TITLE,
            "state": "answered",
            "parts": [{
                "id": PROMOTE_PART,
                "spec": {
                    "kind": "preflight_approval",
                    "category": "deploy",
                    "action": "Promote", "target": "Vercel pill-site", "undo": "Roll back",
                    "outward_kind": "deploy",
                    "outward_action_id": "oac_01ARZ3NDEKTSV4RRFFQ69G5FAV",
                    "facts": [{ "label": "Deploy", "value": "dpl2" }],
                    "deliverables": [{ "deliverable": deliverable }],
                },
                "answer": { "value": { "kind": "yes" }, "by": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "at": 1, "through": "web", "on": {} },
            }],
            "raised": { "by": { "kind": "hub" }, "at": 1 },
            "rev": 1, "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("an ask: {err}"));
        assert_eq!(approved(&ask).map(|a| a.deliverable), Some(deliverable.clone()));
        assert!(promotes(&ask, &deliverable, Some("dpl2")) && promotes(&ask, &deliverable, None) && !promotes(&ask, &deliverable, Some("dpl9")));
        let mut lapsed = ask.clone();
        lapsed.parts[0].answer.as_mut().unwrap().lapsed = Some("moved on".into());
        assert_eq!(approved(&lapsed), None, "a lapsed yes runs nothing");
        let mut withdrawn = ask.clone();
        withdrawn.state = AskState::Withdrawn;
        assert_eq!(approved(&withdrawn), None, "a withdrawn ask runs nothing");
        let mut said_no = ask.clone();
        said_no.parts[0].answer.as_mut().unwrap().value = AnswerValue::No;
        assert_eq!(approved(&said_no), None);
        // One given for the member runs nothing, though it names him; the
        // action it recorded is still found, to be settled.
        let mut by_assistant = ask.clone();
        by_assistant.parts[0].answer.as_mut().unwrap().through = pill_proto::ask::ASSISTANT_THROUGH.into();
        let mut by_hive = ask.clone();
        by_hive.parts[0].answer.as_mut().unwrap().hive = Some("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap());
        for given in [&by_assistant, &by_hive] {
            assert!(given.parts[0].answer.as_ref().unwrap().by.is_some(), "the premise: it names the member");
            assert_eq!(approved(given), None, "a yes given for the member runs nothing");
            assert!(recorded_yes(given).is_some(), "its action is settled by the sweep");
        }
        ask.raised.by = Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        assert_eq!(approved(&ask), None, "a thread's own ask never runs the hub's promotion");
        assert!(!promotes(&ask, &deliverable, Some("dpl2")));
    }

    /// P2-3: a yes given after Production moved on is not run.
    #[test]
    fn web_deploy_a_promotion_is_superseded_once_production_moves_on() {
        let preview = json!({ "deploy_id": "dpl2", "environment": "preview", "status": "ready", "previous_healthy_deploy_id": "dpl1" });
        assert_eq!(superseded(Some(&preview), &preview, Some("dpl1")), None, "the preview itself is the head: Prod as asked");
        let first = json!({ "deploy_id": "dpl0", "environment": "preview", "status": "ready" });
        assert_eq!(superseded(Some(&first), &first, None), None, "no Prod then, none now");
        let newer = json!({ "deploy_id": "dpl3", "environment": "production", "status": "ready", "previous_healthy_deploy_id": "dpl1" });
        assert!(superseded(Some(&newer), &preview, Some("dpl1")).is_some(), "a newer Prod deploy");
        let promoted = json!({ "deploy_id": "dpl2", "environment": "production", "status": "ready", "previous_healthy_deploy_id": "dpl1" });
        assert_eq!(superseded(Some(&promoted), &preview, Some("dpl1")), Some("the preview is on Production already"));
        let failed = json!({ "deploy_id": "dpl2", "environment": "production", "status": "failed", "previous_healthy_deploy_id": "dpl1" });
        assert_eq!(superseded(Some(&failed), &preview, Some("dpl1")), None, "a promotion that failed left Prod as it was: asked again, it runs");
        let rolled = json!({ "deploy_id": "dpl0", "environment": "production", "status": "rolled_back" });
        assert!(superseded(Some(&rolled), &preview, Some("dpl1")).is_some(), "a rollback moved Prod");
    }

    #[test]
    fn web_deploy_a_named_target_is_its_deploys_id_address_or_bare_host() {
        let kept = json!({ "provider": "vercel", "deploy_id": "dpl_P1", "url": "https://web-p1.vercel.app" });
        for target in ["dpl_P1", "P1", "https://vercel.com/pill-tech/web/P1", "https://web-p1.vercel.app", "https://web-p1.vercel.app/", "web-p1.vercel.app"] {
            assert!(names_deploy(&kept, target), "{target}");
        }
        for target in ["P2", "web-p2.vercel.app", "", "--yes"] {
            assert!(!names_deploy(&kept, target), "{target}");
        }
    }

    /// What `vercel` 69.1.0 prints, on stderr, as it promotes.
    const BEGUN: &str = "> Successfully created new deployment of web at https://vercel.com/pill-tech/web/N2\n";

    fn run(exit_code: Option<i32>, stdout: &str, stderr: &str) -> IntegrationRunOutput {
        IntegrationRunOutput { exit_code, stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated: false, duration_ms: 1, live_view_url: None }
    }

    #[test]
    fn web_deploy_a_vercel_promotion_is_told_by_its_words_never_its_exit_code() {
        let said = |stdout: &str, stderr: &str| parse("vercel", Call::Promote, &[], stdout, stderr, true).vercel;
        assert_eq!(said("", "> Success! web was promoted to web-p1.vercel.app (dpl_P1) [2s]\n"), Some(VercelSaid::Done));
        assert_eq!(said("", BEGUN), Some(VercelSaid::Building));
        assert_eq!(said("", "> Promote deployment was skipped\n"), Some(VercelSaid::Skipped));
        for unsettled in ["> Promotion has been queued and will begin when the active rolling release completes successfully.\n", "> Rolling Release serving traffic at initial percentage 10\n", "> No deployment promotion in progress\n", ""] {
            assert_eq!(said("", unsettled), Some(VercelSaid::Unsettled), "{unsettled}");
        }
        assert_eq!(said(r#"{"outcome":"promoted"}"#, ""), Some(VercelSaid::Done));
        assert_eq!(said(r#"{"outcome":"accepted"}"#, BEGUN), Some(VercelSaid::Building));
        let begun = parse("vercel", Call::Promote, &[], "", BEGUN, true);
        assert_eq!((begun.deploy_id.as_deref(), begun.url, begun.status, begun.inspect_url.as_deref()), (Some("dpl_N2"), None, Some("building"), Some("https://vercel.com/pill-tech/web/N2")));
        // The owner's own runs, held to the same words.
        let held = |call, out| confirmed("vercel", call, out);
        assert!(held(Call::Rollback, run(Some(0), "", "> Success! web was rolled back to web-p1.vercel.app (dpl_P1) [1s]\n")).is_ok());
        assert!(matches!(held(Call::Rollback, run(Some(0), "", "> Rollback was skipped\n")), Err(RunError::NotRun(_))));
        assert!(matches!(held(Call::Rollback, run(Some(0), "", "> No deployment rollback in progress\n")), Err(RunError::Unconfirmed(_))));
        assert!(matches!(held(Call::Rollback, run(Some(1), "", "> The rollback exceeded its deadline - rerun vercel rollback dpl_P1 to try again\n")), Err(RunError::Unconfirmed(_))));
        assert!(held(Call::Rollback, run(Some(1), "", "Error: Deployment not found (404)\n")).is_ok(), "a refusal is the caller's to tell, by its exit code");
        // A deploy not waited for has only begun.
        assert_eq!(parse("vercel", Call::Deploy(Env::Production), &argv(&["deploy", "--prod", "--no-wait"]), "https://web-1.vercel.app\n", "", true).status, Some("building"));
    }

    #[test]
    fn web_deploy_a_vercel_build_is_ready_only_when_vercel_says_so() {
        let preview = json!({ "provider": "vercel", "deploy_id": "dpl_D1", "url": "https://web-d1.vercel.app", "team_slug": "pill-tech" });
        let begun = parse("vercel", Call::Promote, &[], "", BEGUN, true);
        assert_eq!(plan_inspect_argv(&preview, &begun).unwrap(), argv(&["inspect", "https://vercel.com/pill-tech/web/N2", "--wait", "--timeout=9m", "--json", "--scope", "pill-tech"]));
        let json = |state: &str, url: &str| format!("{{\n  \"id\": \"dpl_N2\",\n  \"name\": \"web\",\n  \"url\": \"{url}\",\n  \"target\": \"production\",\n  \"readyState\": \"{state}\",\n  \"duration\": {{ \"timeToReady\": 41000 }},\n  \"aliases\": [\"web-pill.vercel.app\", \"pill.dev\"]\n}}\n");
        let look = |out: &IntegrationRunOutput| built(&preview, &begun, out);
        let Built::Ready(ready) = look(&run(Some(0), &json("READY", "web-n2.vercel.app"), "")) else { panic!("ready") };
        assert_eq!((ready.deploy_id.as_deref(), ready.url.as_deref(), ready.target_domain.as_deref(), ready.build_duration_ms), (Some("dpl_N2"), Some("https://web-n2.vercel.app"), Some("pill.dev"), Some(41_000)));
        // Its table, of a CLI that prints no JSON; and a JSON cut at the hub's cap.
        let table = |state: &str| format!("  General\n\n    id\t\tdpl_N2\n    name\tweb\n    target\tproduction\n    status\t\u{25cf} {state}\n    url\t\thttps://web-n2.vercel.app\n");
        assert!(matches!(look(&run(Some(0), "", &table("Ready"))), Built::Ready(p) if p.url.as_deref() == Some("https://web-n2.vercel.app")));
        let whole = json("READY", "web-n2.vercel.app");
        assert!(matches!(look(&run(Some(0), &whole[..whole.len() - 30], "")), Built::Ready(_)));
        // Ended without one: a blocked build ends with 0.
        for (state, exit) in [("ERROR", 1), ("CANCELED", 1), ("BLOCKED", 0)] {
            assert!(matches!(look(&run(Some(exit), &json(state, "web-n2.vercel.app"), "")), Built::Failed(..)), "{state}");
        }
        assert!(matches!(look(&run(Some(1), "", &table("Error"))), Built::Failed(..)));
        // Not seen to end, or not told whole: never ready, never failed.
        let stopped = "WARN! stopped waiting after 9 minutes, the deployment is still in progress\n";
        for out in [
            run(Some(1), &json("BUILDING", "web-n2.vercel.app"), stopped),
            run(Some(1), "", stopped),
            run(Some(1), "", &table("Queued")),
            run(Some(1), "", "Error: Not authorized\n"),
            run(Some(0), "", ""),
            run(Some(0), &json("READY", "web-d1.vercel.app"), ""),
            run(Some(0), &json("READY", ""), ""),
            run(Some(0), &json("READY", "web-n2.vercel.app").replace("production", "preview"), ""),
            run(Some(0), &json("READY", "web-n9.vercel.app").replace("dpl_N2", "dpl_N9"), ""),
        ] {
            assert!(matches!(look(&out), Built::Running(_)), "{out:?}");
        }
    }

    #[test]
    fn web_deploy_what_the_provider_printed_names_its_team_and_site() {
        let p = parse("vercel", Call::Deploy(Env::Preview), &argv(&["deploy", "--scope", "team_abc"]), "https://web-1.vercel.app\n", "Inspect: https://vercel.com/pill-tech/web/A1 [1s]\n", true);
        assert_eq!((p.team_slug.as_deref(), external_id_of("vercel", &p, "web").as_deref()), (Some("pill-tech"), Some("pill-tech:web")));
        let site = r#"{"site_id":"3b1c","site_name":"docs","deploy_id":"65f0","deploy_url":"https://65f0--docs.netlify.app"}"#;
        let p = parse("netlify", Call::Deploy(Env::Preview), &argv(&["deploy", "--json", "--site", "docs"]), site, "", true);
        assert_eq!((p.site_id.as_deref(), external_id_of("netlify", &p, "docs").as_deref()), (Some("3b1c"), Some("3b1c")));
        // A page of Vercel's docs in a build's log is no deploy's.
        assert_eq!(vercel_page("https://vercel.com/docs/cli/promote"), None);
    }

    #[test]
    fn web_deploy_words_drop_format_marks_and_ids_are_scoped_by_provider() {
        assert_eq!(one_line("pill\u{200b}-site\u{202e}", 40).as_deref(), Some("pill-site"));
        assert_eq!(safe_url("https://pill\u{200b}.dev/"), None);
        assert_eq!(safe_url("https://0xdeadbeef.pill.dev/"), None);
        assert_eq!(safe_url("https://0xcafe-app.pill.dev/").as_deref(), Some("https://0xcafe-app.pill.dev/"), "a name that only starts with 0x");
        let vercel = Parsed { team_slug: Some("pill-tech".into()), ..Parsed::default() };
        assert_eq!(external_id_of("vercel", &vercel, "web").as_deref(), Some("pill-tech:web"));
        assert_eq!(external_id_of("vercel", &Parsed::default(), "web").as_deref(), Some("web"));
        let netlify = Parsed { site_id: Some("3b1c".into()), ..Parsed::default() };
        assert_eq!(external_id_of("netlify", &netlify, "docs").as_deref(), Some("3b1c"));
        let railway = Parsed { project_id: Some("p1".into()), service_name: Some("api".into()), ..Parsed::default() };
        assert_eq!(external_id_of("railway", &railway, "api").as_deref(), Some("p1:api"));
        let pages = Parsed { target_kind: Some("pages"), ..Parsed::default() };
        assert_eq!(external_id_of("cloudflare", &pages, "site").as_deref(), Some("pages:site"));
        // The Vercel team the deploy ran under, from its Inspect link or `--scope`.
        let p = parse("vercel", Call::Deploy(Env::Preview), &argv(&["deploy"]), "https://web-1.vercel.app\n", "Inspect: https://vercel.com/pill-tech/web/AbC1 [1s]\n", true);
        assert_eq!(p.team_slug.as_deref(), Some("pill-tech"));
        let p = parse("vercel", Call::Deploy(Env::Preview), &argv(&["deploy", "--scope", "other-team"]), "https://web-1.vercel.app\n", "", true);
        assert_eq!(p.team_slug.as_deref(), Some("other-team"));
    }

    /// A deploy's run finds the account it is of past another integration's
    /// connection or profile that does not read, and never past its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_finds_its_account_past_another_integrations_rows() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("web-deploy-past", &["vercel", "docker"]).await;
        // Found, it goes as far as its machine, which is not here.
        let runs = async |profile: Option<&'static str>| run_for_owner(&w.hub.way, "vercel", profile, &argv(&["whoami"])).await.unwrap_err();
        let away = RunError::NotRun(format!("{} is away", w.node));
        for profile in [Some("work"), None] {
            assert_eq!(runs(profile).await, away, "the premise, {profile:?}");
            for table in [Unread::CONNECTIONS, Unread::PROFILES] {
                assert_eq!(w.spoiled(table, "docker", runs(profile)).await, away, "another's {table}, {profile:?}");
                assert_ne!(w.spoiled(table, "vercel", runs(profile)).await, away, "its own {table}, {profile:?}");
            }
        }
        w.end().await;
    }
}
