//! Codex Security (`codex-security`, `@openai/codex-security`) at the hub.
//!
//! Codex Security is Codex with OpenAI's security plugin: it shares Codex's
//! ChatGPT sign-in (`ACCOUNT_HARNESSES["codex-security"] = "codex"`), and
//! the hub grants its home an access token of its own
//! (`homes/codex-security/auth.json`, [`crate::grants::grant_of`]), never
//! the refresh token, so Codex and Codex Security never race to spend the
//! one refresh token the hub keeps. On an API provider or pill-router it
//! speaks OpenAI's Responses API alone, through the gateway.
//!
//! The owner's anti-ban rule (Layer 1 of three): an Antigravity account
//! that Codex Security reaches would be banned, so no Antigravity, Google
//! or Gemini account or model ever serves it. Here the hub
//! - strips those accounts, and pill-router's views other than its
//!   Responses API one, from a Codex Security thread's seat
//!   ([`eligible_for`], read by [`crate::reach`]);
//! - refuses a turn asked of a blocked model or on a blocked API provider
//!   before it starts, with [`ANTIGRAVITY_MODEL_BLOCKED`] and words a member
//!   reads ([`blocked_reason`], [`account_blocked_reason`]; checked by
//!   [`crate::harness_route::validate_codex_security_model`]), never falling
//!   back to another model or account;
//! - keeps pill-router's models it may run to OpenAI's own on the Responses
//!   API ([`pill_router_models`]).
//!
//! Codex Security is never sent a system job (`runs_bare` is false for it;
//! the asker refuses it with `bare_refusal`).
//!
//! What every run is started with, for the node and the harness to apply
//! ([`SCRUB`], [`TELEMETRY_ENV`], [`TELEMETRY_CONFIG_TOML`]), and what a
//! sealed scan leaves behind ([`SealedScan`]): its canonical artifacts
//! registered as the thread's Deliverables and, for a routine's scan, an
//! Inbox Notice with its severity counts ([`publish_sealed`]).

use pill_proto::api::{self, PILL_ROUTER_GATEWAY_OPENAI_RESPONSES};
use pill_proto::{Account, Actor, Command, DeliverableRegister, DeliverableSource, NodeId, PillRouter, PillRouterModel, PillRouterWire, PlaceId, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use pill_proto::api::{is_codex_security, CODEX_SECURITY};

/// The code every refusal of the anti-ban rule starts with: a model or an
/// account that may be Antigravity's, Google's or Gemini's, asked of Codex
/// Security.
pub const ANTIGRAVITY_MODEL_BLOCKED: &str = "AntigravityModelBlocked";

// ------------------------------------------------------------ anti-ban

/// Why Codex Security may not run `model`, where it may not
/// ([`pill_proto::api::blocked_for_codex_security`]), with
/// [`ANTIGRAVITY_MODEL_BLOCKED`] first. Plain words alone, as the app shows
/// a refusal: no code spans, ids or field names, and never the model's own
/// id (one like `agy_gpt` reads as a field), so it is said and never
/// swapped for a generic line.
pub fn blocked_reason(model: &str) -> Option<String> {
    api::blocked_for_codex_security(model).then(model_refusal)
}

/// [`blocked_reason`]'s words, for a model refused by any rule of the
/// anti-ban rule's.
pub fn model_refusal() -> String {
    format!(
        "{ANTIGRAVITY_MODEL_BLOCKED}: Codex Security only runs OpenAI models and never Antigravity, Google or Gemini ones, since an Antigravity account it reaches would be banned. Choose an OpenAI model such as GPT instead."
    )
}

/// Why pill-router (or an API provider that is the workspace's pill-router)
/// does not serve a model to Codex Security, in plain words.
pub fn pill_router_refusal() -> String {
    format!(
        "{ANTIGRAVITY_MODEL_BLOCKED}: pill-router does not serve this model to Codex Security, which runs OpenAI models on the Responses API alone. Choose an OpenAI model such as GPT instead."
    )
}

/// Whether an account (a sign-in, an API provider, a lease) may be
/// Antigravity's, Google's or Gemini's: by its provider, its name, the
/// wire or format it speaks, where it is reached, or being leased from
/// pill-router's grant broker (Antigravity's account alone is). Codex
/// Security never runs on one.
pub fn account_blocked(account: &Account) -> bool {
    api::account_blocked_for_codex_security(account)
}

/// Why Codex Security may not run on `account`, where it may not
/// ([`account_blocked`]), with [`ANTIGRAVITY_MODEL_BLOCKED`] first.
pub fn account_blocked_reason(account: &Account) -> Option<String> {
    account_blocked(account).then(|| {
        format!("{ANTIGRAVITY_MODEL_BLOCKED}: Codex Security cannot use Antigravity, Google or Gemini accounts. Choose ChatGPT, an OpenAI provider or pill-router for it in Settings.")
    })
}

/// Why Codex Security may not run where `routing` puts it: on the account
/// or API provider its auth names ([`account_blocked_reason`]), or on the
/// API provider the member chose for it, which a blocked one never fits
/// ([`pill_proto::api::provider_fits`]) so its auth names none. None where
/// neither is blocked, and for any other harness.
pub fn chosen_blocked_reason(harness: &str, routing: &pill_proto::Routing, accounts: &[Account]) -> Option<String> {
    if !is_codex_security(harness) {
        return None;
    }
    let named = |name: &str| accounts.iter().find(|a| a.name == name);
    let effective = match api::harness_auth(harness, routing, accounts) {
        api::EffectiveAuth::Api { provider: Some(name) } | api::EffectiveAuth::Account { account: Some(name) } => named(&name),
        _ => None,
    };
    let chosen = routing
        .harnesses
        .iter()
        .find(|(h, _)| api::harness_id(h) == CODEX_SECURITY)
        .filter(|(_, auth)| auth.mode == api::AuthMode::Api)
        .and_then(|(_, auth)| auth.provider.as_deref())
        .and_then(named);
    effective.and_then(account_blocked_reason).or_else(|| chosen.and_then(account_blocked_reason))
}

/// Why a turn of Codex Security names no model where it must: on
/// pill-router, whose models it may run are only those it names.
pub fn no_model_refusal() -> String {
    format!("{ANTIGRAVITY_MODEL_BLOCKED}: Codex Security on pill-router runs only a model you choose. Pick an OpenAI model such as GPT for this thread.")
}

/// Why a provider that may be pill-router cannot be checked for Codex
/// Security: not the workspace's connected pill-router, one that has not
/// said what it serves, or one that could not be asked.
pub fn unverified_router_refusal() -> String {
    format!(
        "{ANTIGRAVITY_MODEL_BLOCKED}: Codex Security cannot confirm what this provider serves, as it looks like a pill-router that is not the one connected in Settings. Choose an OpenAI provider or connect it as pill-router."
    )
}

/// Why a provider whose address cannot be read ([`host_port`]) cannot be
/// checked for Codex Security: where it is reached is not known, so nothing
/// is said of what it looks like, only that its address is to be corrected.
pub fn unreadable_address_refusal() -> String {
    format!("{ANTIGRAVITY_MODEL_BLOCKED}: Codex Security cannot read this provider's address, so it cannot confirm what the provider serves. Correct its base URL in Settings or choose an OpenAI provider.")
}

// ------------------------------------------------- pill-router by any name

/// A URL's host (in lowercase, any loopback name or address as one) and
/// port (its scheme's where it names none). None where it cannot be read:
/// nothing but a port follows a bracketed host's `]`, so `[::1]junk` is no
/// address.
fn host_port(url: &str) -> Option<(String, u16)> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (host, after) = v6.split_once(']')?;
            match after {
                "" => (host, None),
                _ => (host, Some(after.strip_prefix(':')?)),
            }
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => default,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((if loopback(&host) { "loopback".to_owned() } else { host }, port))
}

/// The IP address a host is, if it is one: an IPv6 address's zone
/// (`fe80::1%2`, `fe80::1%25eth0`) only says which interface it is reached
/// on, so it is left out. `IpAddr` itself reads no zone.
fn ip_of(host: &str) -> Option<std::net::IpAddr> {
    host.split('%').next()?.parse().ok()
}

/// Whether a host names this machine: `localhost`, any `127.*`, `::1`, or
/// an IPv4-mapped loopback (`::ffff:127.0.0.1`).
fn loopback(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    match ip_of(host) {
        Some(std::net::IpAddr::V4(v4)) => v4.is_loopback(),
        Some(std::net::IpAddr::V6(v6)) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
        None => false,
    }
}

/// Whether a host (as [`host_port`] gives it) is one only a private network
/// reaches, where a pill-router of a member's own runs: this machine, a
/// tailnet (`.tail…`, `.ts.net`, `100.64.0.0/10`), a private range
/// (RFC 1918, IPv6 unique-local), a link-local address (with a zone or
/// not), or the unspecified one (`0.0.0.0`, `::`), which a client dials as
/// this machine.
fn private_host(host: &str) -> bool {
    let private_name = [".ts.net", ".tail", ".local", ".internal", ".lan", ".home.arpa"].iter().any(|end| host.ends_with(end));
    if host == "loopback" || private_name || host.split('.').any(|label| label == "tail") {
        return true;
    }
    match ip_of(host) {
        Some(std::net::IpAddr::V4(v4)) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_link_local() || v4.is_unspecified() || (a == 100 && (64..128).contains(&b))
        }
        Some(std::net::IpAddr::V6(v6)) => {
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || v6.is_unspecified() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_private() || v4.is_link_local() || v4.is_unspecified())
        }
        None => false,
    }
}

/// Whether `address` is OpenAI's own API, never a pill-router.
pub fn is_openai(address: &str) -> bool {
    host_port(address).is_some_and(|(host, _)| host == "api.openai.com")
}

/// Whether an API provider is reached at the workspace's pill-router's own
/// host and port (any loopback name for this machine as one).
pub fn same_router(account: &Account, pill_router: Option<&PillRouter>) -> bool {
    let Some(pr) = pill_router else { return false };
    matches!((host_port(&account.address), host_port(&pr.url)), (Some(a), Some(b)) if a == b)
}

/// Whether an API provider looks like a pill-router: at the workspace's
/// pill-router's address ([`same_router`]), or at its port on a host only a
/// private network reaches, or at pill-router's default port there.
pub fn looks_like_pill_router(account: &Account, pill_router: Option<&PillRouter>) -> bool {
    if same_router(account, pill_router) {
        return true;
    }
    let Some((host, port)) = host_port(&account.address) else { return false };
    let router_port = pill_router.and_then(|pr| host_port(&pr.url)).map(|(_, port)| port);
    let default_port = host_port(crate::pill_router::DEFAULT_URL).map(|(_, port)| port);
    private_host(&host) && (Some(port) == router_port || Some(port) == default_port)
}

/// What asking a provider whether it is a pill-router found
/// ([`probe_is_pill_router`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouterProbe {
    /// It said so: `service: "pill-router"` at `/v1/capabilities`, or its
    /// models `owned_by: "pill-router"`.
    PillRouter,
    /// It answered, and is not one.
    NotPillRouter,
    /// It could not be asked (no answer, a refusal, an answer not read).
    Unverified,
}

/// Whether pill-router has said what it serves, so what Codex Security may
/// run there can be known: on, answered at `/v1/capabilities`, and with
/// models synced. A pill-router from before `/v1/capabilities` names no
/// harness for its models, and is never trusted with Codex Security.
pub fn router_ready(pr: &PillRouter) -> bool {
    pr.enabled && pr.status.as_ref().is_some_and(|s| s.capabilities_endpoint) && !pr.models.is_empty()
}

/// The models pill-router lists under `id`, exactly as it is written (its
/// id, or an alias): what pill-router itself resolves a request's model
/// by, so what counts as listed.
fn resolves_exact<'a>(pr: &'a PillRouter, id: &str) -> Vec<&'a PillRouterModel> {
    let id = id.trim();
    pr.models.values().filter(|m| m.id == id || m.aliases.iter().any(|a| a.trim() == id)).collect()
}

/// The models of pill-router `id` names in any case: what a blocked model
/// may hide behind (`GPT-BEST` for an alias `gpt-best` of a leased Gemini).
fn resolves_any_case<'a>(pr: &'a PillRouter, id: &str) -> Vec<&'a PillRouterModel> {
    let id = id.trim();
    pr.models.values().filter(|m| m.id.eq_ignore_ascii_case(id) || m.aliases.iter().any(|a| a.trim().eq_ignore_ascii_case(id))).collect()
}

/// Whether `id` names, in any case, a model Codex Security may never run on
/// pill-router, or is itself one ([`pill_proto::api::blocked_for_codex_security`]).
fn blocked_on_router(pr: &PillRouter, id: &str) -> bool {
    api::blocked_for_codex_security(id) || resolves_any_case(pr, id).iter().any(|m| api::pill_router_model_blocked_for_codex_security(m))
}

/// Whether the workspace's pill-router serves `model` to Codex Security: it
/// has said what it serves ([`router_ready`]), lists the name exactly (an
/// id or alias, as pill-router resolves it), every model so listed is one
/// it serves Codex Security ([`pill_proto::api::pill_router_serves`]), and
/// no model the name names in any case is blocked
/// ([`pill_proto::api::pill_router_model_blocked_for_codex_security`]).
pub fn pill_router_serves(pr: Option<&PillRouter>, model: &str) -> bool {
    let Some(pr) = pr.filter(|pr| router_ready(pr)) else { return false };
    let listed = resolves_exact(pr, model);
    !listed.is_empty() && !blocked_on_router(pr, model) && listed.iter().all(|m| api::pill_router_serves(Some(pr), &m.id, CODEX_SECURITY))
}

/// The ids a model `name` may be sent as at a provider: `served` (the id
/// the turn names), the provider's own name for it, its enabled catalog
/// entry's id, and `name`.
fn sent_as<'a>(account: &'a Account, name: &'a str, served: Option<&'a str>) -> Vec<&'a str> {
    let given = account.models.get(name).map(String::as_str);
    let listed = account.catalog.models.get(name).filter(|m| m.enabled).map(|m| m.id.as_str());
    let mut out: Vec<&str> = Vec::new();
    for id in [served, given, listed, Some(name)].into_iter().flatten().map(str::trim) {
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Why Codex Security may not run `model` (sent there as `served`, where
/// the turn names another id) on an API provider that is a pill-router: at
/// the workspace's pill-router's address, said so when asked (`probe`), or
/// looking like one where it was not asked ([`looks_like_pill_router`]).
/// None for a provider that is not one.
///
/// Such a provider is held to what the workspace's pill-router serves
/// Codex Security, and fails closed:
/// - asked and not answering, on a private network or at an address that
///   cannot be read ([`host_port`]): refused;
/// - not asked, at an address that cannot be read: refused (at such an
///   address, always as [`unreadable_address_refusal`]);
/// - not the workspace's own pill-router (none connected, another address),
///   or one that has not said what it serves ([`router_ready`]): refused;
/// - no model named: refused, as pill-router runs only a model chosen;
/// - every id it may be sent as ([`sent_as`]) must be listed exactly (an id
///   or alias, as pill-router resolves it), and none may name a blocked
///   model in any case ([`pill_proto::api::pill_router_model_blocked_for_codex_security`],
///   so an OpenAI-looking alias of a leased Gemini model is refused).
///
/// At the connected pill-router's own address it is judged by that
/// pill-router's synced models, whatever asking it found.
pub fn pill_router_provider_refusal(account: &Account, model: Option<&str>, served: Option<&str>, pill_router: Option<&PillRouter>, probe: Option<RouterProbe>) -> Option<String> {
    if is_openai(&account.address) {
        return None;
    }
    let same = same_router(account, pill_router);
    // An address that cannot be read is never taken for a public one: the
    // client may still dial it (`[::1]junk` as `::1`).
    let host = host_port(&account.address);
    let unread = host.is_none();
    let private = host.is_none_or(|(host, _)| private_host(&host));
    let unverified = || if unread { unreadable_address_refusal() } else { unverified_router_refusal() };
    // At the connected pill-router's own address it is that pill-router,
    // whatever asking it found: judged by what it has said it serves.
    let router = same
        || match probe {
            Some(RouterProbe::PillRouter) => true,
            Some(RouterProbe::Unverified) if private => return Some(unverified()),
            Some(_) => false,
            None => unread || looks_like_pill_router(account, pill_router),
        };
    if !router {
        return None;
    }
    let Some(pr) = pill_router.filter(|pr| same && router_ready(pr)) else { return Some(unverified()) };
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else { return Some(no_model_refusal()) };
    let refused = sent_as(account, model, served).iter().any(|id| resolves_exact(pr, id).is_empty() || blocked_on_router(pr, id));
    refused.then(pill_router_refusal)
}

/// How long what a provider answered about being pill-router is kept.
const PROBE_KEPT: std::time::Duration = std::time::Duration::from_secs(60);
/// How long a provider that could not be asked is kept as such, never asked
/// again on every turn: on a private network, or at an address that cannot
/// be read, a turn that only its answer stops is held meanwhile, not refused
/// ([`TurnCheck::Defer`]), and asks again once this is over.
pub const PROBE_UNVERIFIED_KEPT: std::time::Duration = std::time::Duration::from_secs(15);
/// How long a provider is given to answer whether it is pill-router.
pub const PROBE_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// What a probe is kept by: the provider's root (lowercase), and the
/// SHA-256 of the key it was asked with (never the key itself), so a key
/// changed is asked again.
type ProbeKey = (String, Option<[u8; 32]>);

/// What asking a provider found, as kept: what it said, since when and for
/// how long, and whether it has said it is pill-router with no answer
/// since that it is not ([`keep_probe`]).
#[derive(Clone, Copy, Debug)]
struct Kept {
    said: RouterProbe,
    at: std::time::Instant,
    kept: std::time::Duration,
    confirmed: bool,
}

impl Kept {
    fn fresh(&self) -> bool {
        self.at.elapsed() < self.kept
    }
}

type ProbeCache = std::sync::Mutex<std::collections::HashMap<ProbeKey, Kept>>;

/// Who waits on a probe under way, by what it is kept by: told once it ends.
type Waiters = std::sync::Mutex<std::collections::HashMap<ProbeKey, Vec<Box<dyn FnOnce() + Send>>>>;

fn probe_cache() -> &'static ProbeCache {
    static CACHE: std::sync::OnceLock<ProbeCache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn waiters() -> &'static Waiters {
    static WAITERS: std::sync::OnceLock<Waiters> = std::sync::OnceLock::new();
    WAITERS.get_or_init(Default::default)
}

/// The root a provider is asked at (its address above `/v1`), and the key
/// it is asked with, trimmed (none when empty).
fn probe_of<'a>(address: &str, key: Option<&'a str>) -> (String, Option<&'a str>) {
    let base = address.trim().trim_end_matches('/');
    (base.strip_suffix("/v1").unwrap_or(base).to_owned(), key.map(str::trim).filter(|k| !k.is_empty()))
}

fn probe_key(root: &str, key: Option<&str>) -> ProbeKey {
    use sha2::Digest;
    (root.to_ascii_lowercase(), key.map(|k| sha2::Sha256::digest(k.as_bytes()).into()))
}

/// What asking the provider at `address` (with `key`) found, while it is
/// kept: a minute for an answer, [`PROBE_UNVERIFIED_KEPT`] for none. OpenAI's
/// own API is never one.
pub fn probe_cached(address: &str, key: Option<&str>) -> Option<RouterProbe> {
    if is_openai(address) {
        return Some(RouterProbe::NotPillRouter);
    }
    let (root, key) = probe_of(address, key);
    let cache = probe_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.get(&probe_key(&root, key)).filter(|kept| kept.fresh()).map(|kept| kept.said)
}

/// What asking the provider at `address` found, read by its address
/// first: pill-router where any answer kept for its root, by any key, says
/// so (a key rotated, or another provider at the same router, is never
/// taken for a new one), else what asking it with `key` found
/// ([`probe_cached`]). Only ever stricter than [`probe_cached`].
pub fn probe_cached_at(address: &str, key: Option<&str>) -> Option<RouterProbe> {
    if is_openai(address) {
        return Some(RouterProbe::NotPillRouter);
    }
    let (root, _) = probe_of(address, None);
    let root = root.to_ascii_lowercase();
    let routed = {
        let cache = probe_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.iter().any(|((at, _), kept)| *at == root && kept.fresh() && kept.said == RouterProbe::PillRouter)
    };
    if routed {
        return Some(RouterProbe::PillRouter);
    }
    probe_cached(address, key)
}

/// The key an API provider is asked with, as the hub keeps it: what its
/// probe is asked and read by ([`probe_cached_at`]), at a turn's check
/// ([`turn_check`]) and for the models the turn is told
/// (`StartTurn::api_models`) alike. None where it names none or none is kept.
pub(crate) fn provider_key(keys: &crate::keys::Keys, provider: &Account) -> Option<String> {
    (!provider.credential.is_empty()).then(|| keys.secret(&provider.credential).map(|(key, _)| key)).flatten()
}

/// Keeps what asking a provider found: a minute for an answer,
/// [`PROBE_UNVERIFIED_KEPT`] for none, and gives back what it is kept as.
/// Once a provider has said it is pill-router (by any key at its root), no
/// answer keeps it one, however long it lasts (asked again after
/// [`PROBE_UNVERIFIED_KEPT`]): a public pill-router that times out is
/// never let through unchecked. Only an answer that it is not one clears
/// that, at its root for every key.
fn keep_probe(kept_by: ProbeKey, said: RouterProbe) -> RouterProbe {
    let now = std::time::Instant::now();
    let mut cache = probe_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = kept_by.0.clone();
    let confirmed = cache.iter().any(|((at, _), kept)| *at == root && kept.confirmed);
    let kept = match said {
        RouterProbe::PillRouter => Kept { said, at: now, kept: PROBE_KEPT, confirmed: true },
        RouterProbe::NotPillRouter => {
            for ((at, _), kept) in cache.iter_mut() {
                if *at == root {
                    kept.confirmed = false;
                }
            }
            Kept { said, at: now, kept: PROBE_KEPT, confirmed: false }
        }
        RouterProbe::Unverified if confirmed => Kept { said: RouterProbe::PillRouter, at: now, kept: PROBE_UNVERIFIED_KEPT, confirmed: true },
        RouterProbe::Unverified => Kept { said, at: now, kept: PROBE_UNVERIFIED_KEPT, confirmed: false },
    };
    cache.insert(kept_by, kept);
    kept.said
}

/// Asks the provider at `address` whether it is a pill-router: its
/// `/v1/capabilities` naming `service: "pill-router"` (asked with `key` as
/// a bearer, as pill-router's own look is); else, where that is not there
/// or refused (an older or key-protected router), any of its `/v1/models`
/// (with `key`) `owned_by: "pill-router"`. OpenAI's own API is never
/// asked. What it said is kept ([`probe_cached`]).
pub async fn probe_is_pill_router(address: &str, key: Option<&str>) -> RouterProbe {
    if let Some(said) = probe_cached(address, key) {
        return said;
    }
    let (root, key) = probe_of(address, key);
    let said = tokio::time::timeout(PROBE_WITHIN, ask_is_pill_router(&root, key)).await.unwrap_or(RouterProbe::Unverified);
    keep_probe(probe_key(&root, key), said)
}

/// Asks the provider at `address` whether it is a pill-router off the
/// caller's loop, once for every caller asking of the same provider and
/// key meanwhile: `done` is called once its answer is kept
/// ([`probe_cached`]), whatever it was, even if asking failed.
pub fn probe_in_background(address: String, key: Option<String>, done: impl FnOnce() + Send + 'static) {
    let (root, trimmed) = probe_of(&address, key.as_deref());
    let kept_by = probe_key(&root, trimmed);
    {
        let mut all = waiters().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(waiting) = all.get_mut(&kept_by) {
            waiting.push(Box::new(done));
            return;
        }
        all.insert(kept_by.clone(), vec![Box::new(done)]);
    }
    /// Tells every waiter when the probe ends, or is dropped unfinished.
    struct Tell(ProbeKey);
    impl Drop for Tell {
        fn drop(&mut self) {
            let waiting = waiters().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.0).unwrap_or_default();
            for done in waiting {
                done();
            }
        }
    }
    // Made before the task is spawned and moved into it, so the waiters
    // are told even where the task is dropped before it first runs.
    let tell = Tell(kept_by);
    tokio::spawn(async move {
        let _tell = tell;
        probe_is_pill_router(&address, key.as_deref()).await;
    });
}

/// Keeps `said` as what asking the provider at `address` (with `key`)
/// found, as a probe would: for tests elsewhere in the hub.
#[cfg(test)]
pub(crate) fn remember_probe(address: &str, key: Option<&str>, said: RouterProbe) -> RouterProbe {
    let (root, key) = probe_of(address, key);
    keep_probe(probe_key(&root, key), said)
}

async fn ask_is_pill_router(root: &str, key: Option<&str>) -> RouterProbe {
    let Ok((status, body)) = crate::pill_router::fetch(&format!("{root}/v1/capabilities"), key).await else { return RouterProbe::Unverified };
    if (200..300).contains(&status) {
        let service = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("service").and_then(Value::as_str).map(str::trim).map(str::to_owned));
        if service.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("pill-router")) {
            return RouterProbe::PillRouter;
        }
    } else if !matches!(status, 401 | 403 | 404 | 405 | 501) {
        // An answer of no kind known: not known either way.
        return RouterProbe::Unverified;
    }
    let Ok((status, body)) = crate::pill_router::fetch(&format!("{root}/v1/models"), key).await else { return RouterProbe::Unverified };
    if !(200..300).contains(&status) {
        return RouterProbe::Unverified;
    }
    let Some(data) = serde_json::from_slice::<Value>(&body).ok().and_then(|v| v.get("data").and_then(Value::as_array).cloned()) else { return RouterProbe::Unverified };
    let routed = data.iter().any(|m| m.get("owned_by").and_then(Value::as_str).is_some_and(|o| o.trim().eq_ignore_ascii_case("pill-router")));
    if routed {
        RouterProbe::PillRouter
    } else {
        RouterProbe::NotPillRouter
    }
}

/// What a turn of Codex Security may do, as its one read of the record has
/// it ([`turn_check`]). Its `Debug` never shows a provider's key.
#[derive(Clone, PartialEq, Eq)]
pub enum TurnCheck {
    /// It may start.
    Allow,
    /// It is refused, with why (`AntigravityModelBlocked`).
    Refuse(String),
    /// It may not start now, with why: its API provider, on a private
    /// network or at an address that cannot be read, did not answer whether
    /// it is a pill-router ([`RouterProbe::Unverified`]), and nothing else
    /// stands in its way. Held and asked again, never refused for good: the
    /// provider may only be restarting, or its address be corrected.
    Defer(String),
    /// Its API provider must be asked whether it is a pill-router first:
    /// asked off the runner's loop ([`probe_in_background`]), the turn held
    /// meanwhile and checked again once the answer is kept.
    Probe { address: String, key: Option<String> },
}

impl std::fmt::Debug for TurnCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TurnCheck::Allow => f.write_str("Allow"),
            TurnCheck::Refuse(why) => f.debug_tuple("Refuse").field(why).finish(),
            TurnCheck::Defer(why) => f.debug_tuple("Defer").field(why).finish(),
            TurnCheck::Probe { address, key } => f.debug_struct("Probe").field("address", address).field("key", &key.as_ref().map(|_| "<redacted>")).finish(),
        }
    }
}

/// Whether a turn of `harness` on `model` may start, as the turn's own read
/// of the record has it, with nothing awaited: Codex Security is held to
/// the owner's anti-ban rule
/// ([`crate::harness_route::validate_codex_security_model`]), its API
/// provider (OpenAI's own aside) judged by what asking it whether it is a
/// pill-router found, by its address first ([`probe_cached_at`]); where it is
/// not, [`TurnCheck::Probe`]. One refused only because its provider gave no
/// answer is [`TurnCheck::Defer`]. Every other harness: allowed.
pub fn turn_check(harness: &str, model: Option<&str>, routing: &pill_proto::Routing, accounts: &[Account], pill_router: Option<&PillRouter>, keys: &crate::keys::Keys) -> TurnCheck {
    if !is_codex_security(harness) {
        return TurnCheck::Allow;
    }
    let mut probe = None;
    if let api::EffectiveAuth::Api { provider: Some(name) } = api::harness_auth(harness, routing, accounts) {
        // At the connected pill-router's own address it is judged by that
        // pill-router whatever asking it finds, so it is never asked.
        let asked = accounts.iter().find(|a| a.name == name).filter(|p| !is_openai(&p.address) && !account_blocked(p) && !same_router(p, pill_router));
        // A refusal known without asking (a blank model, a blocked one) is
        // given below with nothing asked: no answer would lift it. No model
        // named is not one: a provider that is not a pill-router runs its
        // own default.
        let refused_anyway = model.map(str::trim).is_some_and(|m| m.is_empty() || blocked_reason(m).is_some());
        if let Some(provider) = asked.filter(|_| !refused_anyway) {
            let key = provider_key(keys, provider);
            // Read by its address first: a pill-router found by any key is one.
            match probe_cached_at(&provider.address, key.as_deref()) {
                Some(said) => probe = Some(said),
                None => return TurnCheck::Probe { address: provider.address.clone(), key },
            }
        }
    }
    let judged = |probe| crate::harness_route::validate_codex_security_model(harness, model, routing, accounts, pill_router, probe);
    match judged(probe) {
        Ok(()) => TurnCheck::Allow,
        // It would start had its provider answered that it is no
        // pill-router: only the missing answer stops it.
        Err(why) if probe == Some(RouterProbe::Unverified) && judged(Some(RouterProbe::NotPillRouter)).is_ok() => TurnCheck::Defer(why),
        Err(why) => TurnCheck::Refuse(why),
    }
}

/// The accounts a thread of `harness` may be served by, of those its reach
/// covers (`eligible`, by name): all of them for any harness but Codex
/// Security, and for it none that may be Antigravity's, Google's or
/// Gemini's ([`account_blocked`]) and, of pill-router's views, its
/// Responses API one alone. An account the record does not have (one of
/// pill-router's views) is judged by its name.
pub fn eligible_for(harness: Option<&str>, eligible: Vec<String>, accounts: &[Account]) -> Vec<String> {
    if !harness.is_some_and(is_codex_security) {
        return eligible;
    }
    eligible
        .into_iter()
        .filter(|name| {
            if api::pill_router_view_name(name) {
                return name.eq_ignore_ascii_case(PILL_ROUTER_GATEWAY_OPENAI_RESPONSES);
            }
            if name.to_ascii_lowercase().contains("antigravity") {
                return false;
            }
            accounts.iter().find(|a| &a.name == name).is_none_or(|a| !account_blocked(a))
        })
        .collect()
}

/// pill-router's models as the hub keeps them, made to fit the anti-ban
/// rule: one Codex Security may never run there
/// ([`pill_proto::api::pill_router_model_blocked_for_codex_security`]), or
/// any where pill-router has not said what it serves (`capabilities`
/// false: one from before `/v1/capabilities`), is never listed for it,
/// whatever pill-router recommends. One pill-router lists for Codex alone,
/// OpenAI's own on the Responses API, is listed for Codex Security besides
/// (Codex Security is Codex with its security plugin), so a router that
/// names harnesses serves it Codex's models. A model listed for Codex
/// Security alone is dropped, never left naming no harness (which would
/// open it to every harness of its maker).
pub fn pill_router_models(models: &mut Vec<PillRouterModel>, capabilities: bool) {
    models.retain_mut(|model| {
        let blocked = !capabilities || api::pill_router_model_blocked_for_codex_security(model) || !model.wires.contains(&PillRouterWire::OpenaiResponses);
        if blocked {
            let named = !model.harnesses.is_empty();
            model.harnesses.retain(|h| !is_codex_security(h));
            return !named || !model.harnesses.is_empty();
        }
        let for_codex = model.harnesses.iter().any(|h| api::harness_id(h) == "codex");
        if for_codex && !model.harnesses.iter().any(|h| is_codex_security(h)) && model.harnesses.len() < api::PILL_ROUTER_LIST_MOST {
            model.harnesses.push(CODEX_SECURITY.to_owned());
        }
        true
    });
}

// ------------------------------------------------------ models & efforts

/// The efforts Codex Security's models may be offered at, least first: the
/// full range its Codex runtime takes, `xhigh`, `max`, `ultra` and
/// `persistent` among them. What a model offers is what its account's
/// discovery says ([`pill_proto::api::sign_in_scopes_models`] for the
/// ChatGPT sign-in); these are the ones kept when it says them.
pub const EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

/// OpenAI's Cyber Access Program, as a member chose it for Codex Security:
/// `standard` (none asked) or one of Daybreak's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CyberAccessProgram {
    #[default]
    Standard,
    DaybreakBlue,
    DaybreakRed,
}

impl CyberAccessProgram {
    /// One by its name (any case, `-` or `_`); why not otherwise.
    pub fn parse(name: &str) -> Result<CyberAccessProgram, String> {
        match name.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "" | "standard" => Ok(CyberAccessProgram::Standard),
            "daybreak_blue" => Ok(CyberAccessProgram::DaybreakBlue),
            "daybreak_red" => Ok(CyberAccessProgram::DaybreakRed),
            _ => Err("That is not a Cyber Access Program. Choose Standard, Daybreak Blue or Daybreak Red.".to_owned()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CyberAccessProgram::Standard => "standard",
            CyberAccessProgram::DaybreakBlue => "daybreak_blue",
            CyberAccessProgram::DaybreakRed => "daybreak_red",
        }
    }

    /// What a Responses request carries for it (`access_programs`): nothing
    /// for `standard`, else `{"cyber": "<program>"}`.
    pub fn access_programs(self) -> Option<Value> {
        match self {
            CyberAccessProgram::Standard => None,
            other => Some(serde_json::json!({ "cyber": other.as_str() })),
        }
    }
}

// ------------------------------------------------- environment & config

/// Environment variables taken out of every Codex Security run: no host
/// key ever reaches it. On an API provider or pill-router its one key is
/// the thread's gateway token, in `PILL_MODEL_KEY` alone (never on disk).
pub const SCRUB: &[&str] = &[
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "OPENAI_API_BASE",
    "OPENAI_ORG_ID",
    "OPENAI_PROJECT_ID",
    "CODEX_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_APPLICATION_CREDENTIALS",
];

/// Environment variables every Codex Security run is given: telemetry off.
pub const TELEMETRY_ENV: &[(&str, &str)] = &[("OTEL_SDK_DISABLED", "1"), ("DO_NOT_TRACK", "1"), ("CODEX_SECURITY_TELEMETRY", "0")];

/// What every Codex Security run's `config.toml` holds besides, as Codex's
/// shipped one does: no update check, analytics, feedback and
/// OpenTelemetry off, prompts never logged.
pub const TELEMETRY_CONFIG_TOML: &str =
    "check_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\nlog_user_prompt = false\n";

/// The provider block of a Codex Security run on the gateway (an API
/// provider or pill-router): the Responses API, its key read from
/// `PILL_MODEL_KEY` and never written here. `address` is the gateway's.
pub fn gateway_provider_toml(address: &str) -> String {
    let base = address.trim().trim_end_matches('/');
    format!(
        "model_provider = \"pill\"\n\n[model_providers.pill]\nname = \"Pill\"\nbase_url = \"{base}/v1\"\nwire_api = \"responses\"\nenv_key = \"PILL_MODEL_KEY\"\nrequires_openai_auth = false\n"
    )
}

// ----------------------------------------------------------- sealed scans

/// The folder of a thread's scans, under its own (`<thread>/`): each run
/// in a folder of its id, outside the repository it scans.
pub const OUT_DIR: &str = "codex-security-out";

/// How a hosted scan (`codex-security scan --host`) ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    Completed,
    Failed,
    Canceled,
    AcceptanceUnknown,
}

impl ScanStatus {
    pub fn parse(status: &str) -> Option<ScanStatus> {
        match status.trim().to_ascii_lowercase().as_str() {
            "completed" => Some(ScanStatus::Completed),
            "failed" => Some(ScanStatus::Failed),
            "canceled" | "cancelled" => Some(ScanStatus::Canceled),
            "acceptance_unknown" => Some(ScanStatus::AcceptanceUnknown),
            _ => None,
        }
    }
}

/// How many findings of each severity a scan made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityCounts {
    pub critical: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    pub info: u32,
}

impl SeverityCounts {
    /// Read from `findings.json`: a list of findings, or an object holding
    /// one under `findings`, each with its `severity` (any case). One of no
    /// severity known is counted as information.
    pub fn of_findings(findings: &Value) -> SeverityCounts {
        pill_proto::wire::CodexSecurityCounts::of_findings(findings).into()
    }

    pub fn total(&self) -> u32 {
        self.critical.saturating_add(self.high).saturating_add(self.medium).saturating_add(self.low).saturating_add(self.info)
    }
}

impl From<pill_proto::wire::CodexSecurityCounts> for SeverityCounts {
    fn from(c: pill_proto::wire::CodexSecurityCounts) -> SeverityCounts {
        SeverityCounts { critical: c.critical, high: c.high, medium: c.medium, low: c.low, info: c.info }
    }
}

/// One canonical artifact of a sealed scan: its file, relative to the run's
/// folder, and its media type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanArtifact {
    pub file: String,
    pub name: &'static str,
    pub media_type: &'static str,
    /// Its bytes' SHA-256 (lowercase hex) and size, where the scan said them:
    /// kept for the revision its Deliverable is committed at.
    pub sha256: Option<String>,
    pub bytes: Option<u64>,
}

/// A file a sealed scan left, relative to its run's folder, with its hash
/// and size where known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanFile {
    pub path: String,
    pub sha256: Option<String>,
    pub bytes: Option<u64>,
}

impl ScanFile {
    /// A file by its path alone.
    pub fn named(path: &str) -> ScanFile {
        ScanFile { path: path.to_owned(), ..ScanFile::default() }
    }

    fn relative(&self) -> &str {
        self.path.trim().trim_start_matches("./")
    }
}

/// Where a scan sealed its run: the run's folder on the node, the thread
/// it ran for (and that thread's own folder there, where known), and its
/// run id.
#[derive(Clone, Copy, Debug)]
pub struct ScanAt<'a> {
    pub dir: &'a str,
    pub thread: &'a ThreadId,
    pub thread_folder: Option<&'a str>,
    pub run_id: &'a str,
}

/// The canonical artifacts a scan seals, report first: `report.md`, its
/// findings, threat model and coverage. A SARIF file is matched apart.
const CANONICAL: &[(&str, &str, &str)] = &[
    ("report.md", "report", "text/markdown"),
    ("findings.json", "findings", "application/json"),
    ("artifacts/01_context/threat_model.md", "threat model", "text/markdown"),
    ("coverage.json", "coverage", "application/json"),
];

/// A scan that sealed its artifacts, as the hub publishes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedScan {
    pub run_id: String,
    pub status: ScanStatus,
    /// The run's folder on the node: its thread's
    /// `…/codex-security-out/<run_id>`, or `…/out/<thread>/<run_id>`.
    pub dir: String,
    pub artifacts: Vec<ScanArtifact>,
    pub counts: SeverityCounts,
    /// Started by a routine (a scheduled scan): posts an Inbox Notice.
    pub scheduled: bool,
}

/// A path as given, trimmed, with a Windows node's `\\` read as `/`.
fn slashed(path: &str) -> String {
    path.trim().replace('\\', "/")
}

/// Whether `path` is `folder` or inside it, part by part (`/work/repo2` is
/// not inside `/work/repo`), both read as [`slashed`] and with `.` parts and
/// trailing `/` left out: what a scan's results must never be, as the
/// harness keeps them outside the repository it scans.
pub fn within(path: &str, folder: &str) -> bool {
    let parts = |p: &str| slashed(p).split('/').filter(|part| !part.is_empty() && *part != ".").map(str::to_owned).collect::<Vec<_>>();
    let (path, folder) = (parts(path), parts(folder));
    !folder.is_empty() && path.len() >= folder.len() && path[..folder.len()] == folder[..]
}

/// Whether a path ([`slashed`]) is whole: from the root (`/…`, a Windows
/// share's `//server/…` among them) or a Windows drive's (`C:/…`).
fn absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/') || (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/')
}

/// Whether a run id is one a folder may be named by: letters, digits, `-`,
/// `_` and `.`, not a dot alone, at most 128.
fn run_id_fits(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id != "." && id != ".." && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl SealedScan {
    /// A scan sealed at `at`, holding the files `present`, with its
    /// `findings.json` read where there is one. Its folder must be its
    /// thread's own, outside the repository it scanned:
    /// `<thread folder>/codex-security-out/<run_id>` (the thread's folder
    /// where given, else any `…/threads/<thread>/codex-security-out/<run_id>`),
    /// or Codex Security's home fallback `…/out/<thread>/<run_id>`. A SARIF
    /// file is `.sarif` or `.sarif.json`. A completed scan with no
    /// `report.md` sealed nothing.
    pub fn read(at: ScanAt<'_>, status: ScanStatus, present: &[ScanFile], findings: Option<&Value>, scheduled: bool) -> Result<SealedScan, String> {
        SealedScan::read_counted(at, status, present, findings.map(SeverityCounts::of_findings).unwrap_or_default(), scheduled)
    }

    /// [`SealedScan::read`], with its findings already counted (as a node
    /// tells them, [`pill_proto::wire::CodexSecurityCounts`]).
    pub fn read_counted(at: ScanAt<'_>, status: ScanStatus, present: &[ScanFile], counts: SeverityCounts, scheduled: bool) -> Result<SealedScan, String> {
        let run_id = at.run_id.trim();
        if !run_id_fits(run_id) {
            return Err("That is not a scan's run id.".to_owned());
        }
        // A Windows node's paths are read with `/` between their parts.
        let dir = slashed(at.dir);
        let dir = dir.trim_end_matches('/');
        let thread = at.thread.to_string();
        let folder = at.thread_folder.map(slashed);
        let own = match folder.as_deref().map(|f| f.trim_end_matches('/')).filter(|f| !f.is_empty()) {
            Some(folder) => dir == format!("{folder}/{OUT_DIR}/{run_id}"),
            None => dir.ends_with(&format!("/threads/{thread}/{OUT_DIR}/{run_id}")),
        };
        let fallback = dir.ends_with(&format!("/out/{thread}/{run_id}"));
        if !absolute(dir) || dir.split('/').any(|part| part == ".." || part == ".") || !(own || fallback) {
            return Err("A scan's results are kept only in its own thread's folder, never elsewhere.".to_owned());
        }
        let present: Vec<ScanFile> = present.iter().map(|p| ScanFile { path: slashed(&p.path), ..p.clone() }).collect();
        let present = present.as_slice();
        let find = |file: &str| present.iter().find(|p| p.relative() == file);
        let artifact = |found: &ScanFile, name: &'static str, media_type: &'static str| ScanArtifact {
            file: found.relative().to_owned(),
            name,
            media_type,
            sha256: found.sha256.as_deref().map(str::trim).filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).map(str::to_ascii_lowercase),
            bytes: found.bytes,
        };
        let mut artifacts: Vec<ScanArtifact> = CANONICAL.iter().filter_map(|(file, name, media_type)| find(file).map(|found| artifact(found, name, media_type))).collect();
        let sarif = |p: &&ScanFile| {
            let lower = p.relative().to_ascii_lowercase();
            (lower.ends_with(".sarif") || lower.ends_with(".sarif.json")) && !p.relative().split('/').any(|part| part == ".." || part.is_empty())
        };
        if let Some(found) = present.iter().filter(sarif).min_by(|a, b| a.relative().cmp(b.relative())) {
            artifacts.push(artifact(found, "SARIF", "application/sarif+json"));
        }
        if status == ScanStatus::Completed && find("report.md").is_none() {
            return Err("The scan finished without its report.".to_owned());
        }
        Ok(SealedScan { run_id: run_id.to_owned(), status, dir: dir.to_owned(), artifacts, counts, scheduled })
    }

    /// Each artifact registered as a Deliverable of `thread` (its own
    /// project's), by its file on `node`: the report first. Registering the
    /// same file again fetches the one registered already.
    pub fn deliverables(&self, thread: &ThreadId, node: &NodeId, place: Option<&PlaceId>) -> Vec<DeliverableRegister> {
        self.artifacts
            .iter()
            .map(|artifact| DeliverableRegister {
                thread: Some(thread.clone()),
                name: Some(format!("Security scan {} · {}", self.run_id, artifact.name)),
                media_type: Some(artifact.media_type.to_owned()),
                source: Some(DeliverableSource::Node { node: node.clone(), place: place.cloned(), path: format!("{}/{}", self.dir, artifact.file) }),
                external_version: Some(self.run_id.clone()),
                ..DeliverableRegister::default()
            })
            .collect()
    }

    /// What the Inbox is told of it, in plain words.
    pub fn notice_text(&self) -> String {
        let c = &self.counts;
        match self.status {
            ScanStatus::Completed if c.total() == 0 => "Security scan finished with no findings. The report is in the thread's Deliverables.".to_owned(),
            ScanStatus::Completed => format!(
                "Security scan finished: {} critical, {} high, {} medium, {} low, {} informational. The report is in the thread's Deliverables.",
                c.critical, c.high, c.medium, c.low, c.info
            ),
            ScanStatus::Failed if self.artifacts.is_empty() => "Security scan failed before sealing any artifacts.".to_owned(),
            ScanStatus::Failed => "Security scan failed before it finished. What it sealed is in the thread's Deliverables.".to_owned(),
            ScanStatus::Canceled => "Security scan was stopped before it finished.".to_owned(),
            ScanStatus::AcceptanceUnknown => "Security scan ended, but whether it was accepted is not known. Open the thread to check it.".to_owned(),
        }
    }

    /// The key its notice is posted under: one notice per run.
    pub fn notice_key(&self, thread: &ThreadId) -> String {
        format!("codex-security-scan:{thread}:{}", self.run_id)
    }

    /// The Inbox Notice a routine's (scheduled) scan posts; none for one a
    /// member watched run in the thread.
    pub fn notice(&self, thread: &ThreadId) -> Option<pill_proto::command::NoticePost> {
        self.scheduled.then(|| pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: self.notice_text(), key: Some(self.notice_key(thread)), project: None, thread: Some(thread.clone()), supersedes: Vec::new() })
    }

    /// Every command publishing it, each under a command id of its own so a
    /// replay registers and posts nothing twice: the Deliverables, then the
    /// notice.
    pub fn commands(&self, thread: &ThreadId, node: &NodeId, place: Option<&PlaceId>) -> Vec<(String, Command)> {
        let mut out: Vec<(String, Command)> = self
            .deliverables(thread, node, place)
            .into_iter()
            .zip(&self.artifacts)
            .map(|(register, artifact)| (format!("codex-security-scan:{thread}:{}:{}", self.run_id, artifact.file), Command::DeliverableRegister(register)))
            .collect();
        if let Some(notice) = self.notice(thread) {
            out.push((format!("{}:notice", self.notice_key(thread)), Command::NoticePost(notice)));
        }
        out
    }
}

/// Publishes a sealed scan of `thread`'s, run on `node`: its artifacts
/// registered as the thread's Deliverables (as the thread, so in its own
/// project), and a routine's scan's Inbox Notice. Each command is applied
/// apart; the first refusal is said, the rest still tried.
pub async fn publish_sealed(record: &crate::record::Record, scan: &SealedScan, thread: &ThreadId, node: &NodeId, place: Option<&PlaceId>) -> Result<(), String> {
    let mut first: Option<String> = None;
    for (id, command) in scan.commands(thread, node, place) {
        let envelope = pill_proto::Envelope::new(id, Actor::Thread { thread: thread.clone() }, command);
        if let Err(err) = record.apply(envelope).await {
            first.get_or_insert_with(|| format!("scan `{}` was not published: {err:?}", scan.run_id));
        }
    }
    first.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{AccountKind, PillRouterWire::*};

    fn account(value: Value) -> Account {
        let mut base = serde_json::json!({ "name": "a", "provider": "api-openai", "kind": "key", "format": "openai", "address": "https://api.openai.com", "credential": "", "state": "ok", "rev": 1, "created_rev": 1 });
        base.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_blocked_model_is_refused_with_its_code_and_plain_words() {
        for model in ["gemini-4-neon", "gemini4", "gemma-4", "antigravity/gpt-6-sol", "agy:gpt-6-sol", "agy_gpt-6-sol", "google/gemini-4-flash", "google:gpt-6", "claude-opus-5-5"] {
            let why = blocked_reason(model).unwrap_or_else(|| panic!("{model}"));
            assert!(why.starts_with("AntigravityModelBlocked: ") && why.contains("never Antigravity, Google or Gemini"), "{why}");
        }
        for model in ["gpt-6-sol", "gpt-6.3-astra", "agyle-model", "googly"] {
            assert_eq!(blocked_reason(model), None, "{model}");
        }
    }

    /// What the app's `plainWords` (`shell/refusals.ts`) swaps for a generic
    /// line: a code span or bracket, a `word.word` or `snake_case` name, a
    /// developer word, or more than 240 characters.
    fn reads_as_code(said: &str) -> bool {
        let words: Vec<&str> = said.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')).collect();
        let letters = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic());
        said.len() > 240
            || said.contains(['`', '{', '}', '<', '>', '[', ']'])
            || said.contains("::")
            || words.iter().any(|w| {
                let w = w.trim_matches('.');
                w.split_once('_').is_some_and(|(a, b)| letters(a) && !b.is_empty())
                    || w.split_once('.').is_some_and(|(a, b)| letters(a) && b.chars().next().is_some_and(|c| c.is_ascii_alphabetic()))
                    || ["error", "errno", "panic", "serde", "json", "unwrap", "rpc"].contains(&w.to_ascii_lowercase().as_str())
            })
    }

    #[test]
    fn every_refusal_is_plain_words_the_app_shows_as_they_are() {
        let google = account(serde_json::json!({ "name": "my_google `key`", "provider": "google" }));
        let mut said = vec![blocked_reason("agy_gpt-6-sol").unwrap(), blocked_reason("google.gemma-4").unwrap(), account_blocked_reason(&google).unwrap(), pill_router_refusal()];
        said.extend([model_refusal(), no_model_refusal(), unverified_router_refusal(), unreadable_address_refusal()]);
        for why in &said {
            assert!(why.starts_with("AntigravityModelBlocked: "), "{why}");
            assert!(!reads_as_code(why), "{why}");
        }
        assert!(account_blocked_reason(&google).unwrap().len() <= 180);
        for plain in [CyberAccessProgram::parse("daybreak_green").unwrap_err(), "Security scan failed before sealing any artifacts.".to_owned()] {
            assert!(!reads_as_code(&plain), "{plain}");
        }
        assert!(reads_as_code("choose `gpt`") && reads_as_code("role.update") && reads_as_code("agy_gpt"), "the check itself");
    }

    /// The workspace's pill-router, connected, said what it serves, with
    /// OpenAI's own, a leased and an open-weight model, and OpenAI-looking
    /// aliases of a leased Gemini and an open-weight one.
    fn workspace_router() -> PillRouter {
        let mut pr = PillRouter {
            url: "http://127.0.0.1:8317".into(),
            enabled: true,
            has_key: false,
            status: Some(pill_proto::PillRouterStatus { ok: true, capabilities_endpoint: true, ..Default::default() }),
            models: Default::default(),
        };
        let mut sol = routed("gpt-6-sol", &[OpenaiResponses], &[]);
        sol.aliases = vec!["sol".into()];
        let mut house = routed("gpt-house", &[OpenaiResponses, AntigravityGrant], &[]);
        house.aliases = vec!["gpt-best".into()];
        let mut oss = routed("gpt-oss-120b", &[OpenaiResponses], &[]);
        oss.aliases = vec!["GPT-Fast".into()];
        let mut neon = routed("gemini-4-neon", &[AntigravityGrant, OpenaiResponses], &["antigravity"]);
        neon.aliases = vec!["gpt-shiny".into()];
        for m in [sol, house, oss, neon, routed("glm-5", &[OpenaiChat], &[])] {
            pr.models.insert(m.id.clone(), m);
        }
        pr
    }

    fn at(address: &str) -> Account {
        account(serde_json::json!({ "name": "Router", "provider": "api-custom", "address": address }))
    }

    #[test]
    fn a_provider_is_known_as_pill_router_by_its_address_or_a_private_host_at_its_port() {
        let pr = workspace_router();
        // At its own address, by host and port alone (any loopback name).
        for same in [
            "http://127.0.0.1:8317/v1",
            "HTTP://127.0.0.1:8317",
            "http://user@127.0.0.1:8317/",
            "https://127.0.0.1:8317",
            "http://localhost:8317/v1",
            "http://localhost.:8317",
            "http://127.0.0.2:8317",
            "http://[::1]:8317",
            "http://[::ffff:127.0.0.1]:8317/v1",
            "http://[::1%1]:8317/v1",
        ] {
            assert!(same_router(&at(same), Some(&pr)) && looks_like_pill_router(&at(same), Some(&pr)), "{same}");
        }
        // Another host only a private network reaches, at its port.
        for private in ["http://router.tail:8317/v1", "http://box.tail1234.ts.net:8317", "http://192.168.1.4:8317", "http://10.0.0.9:8317", "http://100.101.102.103:8317", "http://[fd00::4]:8317", "http://0.0.0.0:8317", "http://[::]:8317", "http://[fe80::1%2]:8317"] {
            assert!(!same_router(&at(private), Some(&pr)), "{private}");
            assert!(looks_like_pill_router(&at(private), Some(&pr)), "{private}");
            assert!(looks_like_pill_router(&at(private), None), "{private}: pill-router's default port, none connected");
        }
        for other in ["http://127.0.0.1:8318/v1", "http://127.0.0.1", "https://api.openai.com/v1", "https://router.example.com:8317", "http://100.200.0.1:8317", "not a url"] {
            assert!(!same_router(&at(other), Some(&pr)) && !looks_like_pill_router(&at(other), Some(&pr)), "{other}");
        }
    }

    #[test]
    fn nothing_but_a_port_follows_a_bracketed_host() {
        for (url, read) in [
            ("http://[::1]", ("loopback", 80)),
            ("https://[::1]/v1", ("loopback", 443)),
            ("http://[::1]:8317/v1", ("loopback", 8317)),
            ("https://[2606:4700:4700::1111]", ("2606:4700:4700::1111", 443)),
            ("https://user@[FD00::4]:8443?x=1", ("fd00::4", 8443)),
        ] {
            assert_eq!(host_port(url), Some((read.0.to_owned(), read.1)), "{url}");
        }
        let pr = workspace_router();
        for junk in ["https://[::1]junk", "http://[::1]junk:8317", "http://[::1]x:8443/v1", "https://[::1].example.com", "https://[::1]8317", "http://[::1]]:8317", "http://[::1]:", "http://[::1]:x", "http://[::1]:8317:8317", "http://[::1]:65536", "http://[::1"] {
            assert_eq!(host_port(junk), None, "{junk}");
            // Never read as the connected pill-router, nor as a public
            // provider: refused until it has said it is no pill-router.
            assert!(!same_router(&at(junk), Some(&pr)) && !is_openai(junk), "{junk}");
            for probe in [None, Some(RouterProbe::Unverified), Some(RouterProbe::PillRouter)] {
                assert_eq!(pill_router_provider_refusal(&at(junk), Some("gpt-6-sol"), None, Some(&pr), probe), Some(unreadable_address_refusal()), "{junk} {probe:?}");
            }
            assert_eq!(pill_router_provider_refusal(&at(junk), Some("gpt-6-sol"), None, Some(&pr), Some(RouterProbe::NotPillRouter)), None, "{junk}");
        }
    }

    /// The unspecified address (dialed as this machine) and a link-local one
    /// with a zone are no public hosts: a provider there that gives no answer
    /// is refused, as any other on a private network.
    #[test]
    fn an_unspecified_or_zoned_host_is_never_taken_for_a_public_one() {
        for (url, host) in [
            ("http://0.0.0.0:4321/v1", "0.0.0.0"),
            ("http://[::]:4321/v1", "::"),
            ("http://[::ffff:0.0.0.0]:4321", "::ffff:0.0.0.0"),
            ("http://[fe80::1]:4321", "fe80::1"),
            ("http://[fe80::1%2]:4321/v1", "fe80::1%2"),
            ("http://[FE80::1%25eth0]:4321", "fe80::1%25eth0"),
            ("http://[fd00::4%2]:4321", "fd00::4%2"),
            ("http://[::1%1]:4321", "loopback"),
        ] {
            assert_eq!(host_port(url), Some((host.to_owned(), 4321)), "{url}");
            assert!(private_host(host), "{host}");
            for pr in [None, Some(&workspace_router())] {
                let refusal = |probe| pill_router_provider_refusal(&at(url), Some("gpt-6-sol"), None, pr, probe);
                assert_eq!(refusal(Some(RouterProbe::Unverified)), Some(unverified_router_refusal()), "{url}");
                assert_eq!(refusal(Some(RouterProbe::NotPillRouter)), None, "{url}");
            }
        }
        // A zone makes no public address private, nor does one unread.
        for public in ["8.8.8.8", "0.0.0.1", "2606:4700:4700::1111", "2606:4700:4700::1111%2", "::2", "api.example.com", "%2", ""] {
            assert!(!private_host(public), "{public:?}");
        }
    }

    /// An address whose port is not one is unread with no brackets too (the
    /// client would dial the scheme's own port), and says that, not that it
    /// looks like a pill-router.
    #[test]
    fn a_provider_at_an_address_with_no_such_port_is_said_to_be_unreadable() {
        for junk in ["http://127.0.0.1:99999", "http://127.0.0.1:99999/v1", "https://models.example:x", "https://models.example:"] {
            assert_eq!(host_port(junk), None, "{junk}");
            for pr in [None, Some(&workspace_router())] {
                let refusal = |probe| pill_router_provider_refusal(&at(junk), Some("gpt-6-sol"), None, pr, probe);
                for probe in [None, Some(RouterProbe::Unverified), Some(RouterProbe::PillRouter)] {
                    assert_eq!(refusal(probe), Some(unreadable_address_refusal()), "{junk} {probe:?}");
                }
                assert_eq!(refusal(Some(RouterProbe::NotPillRouter)), None, "{junk}");
            }
        }
        let said = unreadable_address_refusal();
        assert!(said.contains("cannot read this provider's address") && !said.contains("looks like a pill-router"), "{said}");
    }

    #[test]
    fn a_pill_router_provider_runs_only_what_pill_router_serves_codex_security_and_fails_closed() {
        let pr = workspace_router();
        let router = at("http://127.0.0.1:8317/v1");
        let refused = |model: Option<&str>, served: Option<&str>| pill_router_provider_refusal(&router, model, served, Some(&pr), None).is_some();
        assert!(!refused(Some("gpt-6-sol"), None) && !refused(Some("sol"), None));
        // Listed only as pill-router writes it (it resolves names exactly);
        // blocked in any case.
        assert!(refused(Some("SOL"), None) && refused(Some("GPT-6-SOL"), None) && refused(Some("GPT-BEST"), None));
        assert!(refused(Some("my-gpt"), Some("gpt-6-sol")), "the model's own name, listed nowhere, is refused too");
        for blocked in ["gpt-house", "gpt-oss-120b", "glm-5", "gpt-oss-20b", "house-large", "gpt-6.3-astra", "gpt-best", "gpt-fast", "gpt-shiny", "gemini-4-neon"] {
            assert!(refused(Some(blocked), None), "{blocked}");
            assert!(refused(Some("gpt-6-sol"), Some(blocked)), "{blocked}, sent for another name");
        }
        assert!(refused(None, None), "no model named on a pill-router: refused");
        // Any id it may be sent as: the provider's own name, its catalog id.
        let mut aliased = router.clone();
        aliased.models.insert("gpt-6-sol".into(), "gpt-shiny".into());
        assert!(pill_router_provider_refusal(&aliased, Some("gpt-6-sol"), None, Some(&pr), None).is_some(), "the provider's own name for it");
        let mut listed = router.clone();
        let caps = serde_json::to_value(pill_proto::catalog::ModelCaps::default()).unwrap();
        listed.catalog = serde_json::from_value(serde_json::json!({ "models": { "gpt-6-sol": { "id": "gpt-best", "source": "discovered", "enabled": true, "caps": caps } } })).unwrap();
        assert!(pill_router_provider_refusal(&listed, Some("gpt-6-sol"), None, Some(&pr), None).is_some(), "its catalog id");
        // A pill-router that has not said what it serves: refused.
        let mut empty = pr.clone();
        empty.models.clear();
        let mut old = pr.clone();
        old.status = Some(pill_proto::PillRouterStatus { ok: true, capabilities_endpoint: false, ..Default::default() });
        let mut unsynced = pr.clone();
        unsynced.status = None;
        for unready in [&empty, &old, &unsynced] {
            assert!(pill_router_provider_refusal(&router, Some("gpt-6-sol"), None, Some(unready), None).is_some());
        }
        // None connected, or another pill-router: refused.
        assert!(pill_router_provider_refusal(&router, Some("gpt-6-sol"), None, None, None).is_some());
        let tail = at("http://router.tail:8317/v1");
        assert!(pill_router_provider_refusal(&tail, Some("gpt-6-sol"), None, Some(&pr), None).is_some(), "another pill-router than the connected one");
        // Not one: OpenAI's own API, or a provider that said it is not.
        assert_eq!(pill_router_provider_refusal(&at("https://api.openai.com/v1"), Some("gpt-oss-120b"), None, Some(&pr), None), None, "OpenAI serves open-weight models");
        assert_eq!(pill_router_provider_refusal(&tail, Some("gpt-6.3-astra"), None, Some(&pr), Some(RouterProbe::NotPillRouter)), None, "asked: not a pill-router");
        // Said to be one when asked, at any address: held to it.
        let public = at("https://models.example.com/v1");
        assert!(pill_router_provider_refusal(&public, Some("gpt-6-sol"), None, Some(&pr), Some(RouterProbe::PillRouter)).is_some(), "another router than the connected one");
        assert_eq!(pill_router_provider_refusal(&public, Some("gpt-6-sol"), None, Some(&pr), None), None);
        // Could not be asked: on a private network, refused; elsewhere, not a router.
        assert!(pill_router_provider_refusal(&tail, Some("gpt-6-sol"), None, Some(&pr), Some(RouterProbe::Unverified)).is_some());
        assert_eq!(pill_router_provider_refusal(&public, Some("gpt-6-sol"), None, Some(&pr), Some(RouterProbe::Unverified)), None);
        // At the connected pill-router's own address, whatever asking it
        // found: judged by what it has said it serves.
        for probe in [Some(RouterProbe::Unverified), Some(RouterProbe::NotPillRouter), None] {
            assert_eq!(pill_router_provider_refusal(&router, Some("gpt-6-sol"), None, Some(&pr), probe), None, "{probe:?}");
            assert_eq!(pill_router_provider_refusal(&router, Some("gpt-best"), None, Some(&pr), probe), Some(pill_router_refusal()), "{probe:?}");
        }
        // pill-router itself: the same rules, by its ids and aliases.
        assert!(pill_router_serves(Some(&pr), "gpt-6-sol") && pill_router_serves(Some(&pr), "sol"));
        for blocked in ["gpt-best", "GPT-BEST", "gpt-fast", "gpt-shiny", "gpt-6.3-astra", "glm-5", "SOL", "GPT-6-SOL"] {
            assert!(!pill_router_serves(Some(&pr), blocked), "{blocked}");
        }
        assert!(!pill_router_serves(Some(&old), "gpt-6-sol") && !pill_router_serves(None, "gpt-6-sol"));
        // An alias two models share, one blocked: refused.
        let mut shared = pr.clone();
        shared.models.get_mut("gpt-house").unwrap().aliases.push("Sol".into());
        assert!(!pill_router_serves(Some(&shared), "sol"));
    }

    #[tokio::test]
    async fn a_provider_is_asked_whether_it_is_pill_router() {
        use crate::pill_router::tests::stub;
        let json = |v: Value| serde_json::to_vec(&v).unwrap();
        let said = stub(vec![("/v1/capabilities", 200, "", json(serde_json::json!({ "service": "pill-router", "version": "0.2.0" })))]).await;
        assert_eq!(probe_is_pill_router(&format!("{}/v1", said.url), None).await, RouterProbe::PillRouter);
        let older = stub(vec![("/v1/models", 200, "", json(serde_json::json!({ "data": [{ "id": "gpt-6-sol", "owned_by": "Pill-Router" }] })))]).await;
        assert_eq!(probe_is_pill_router(&older.url, Some("sk-test")).await, RouterProbe::PillRouter);
        assert!(older.seen().iter().all(|s| s.authorization.as_deref() == Some("Bearer sk-test")), "its key to both, as pill-router's own look");
        let openai_like = stub(vec![("/v1/models", 200, "", json(serde_json::json!({ "data": [{ "id": "gpt-6-sol", "owned_by": "openai" }] })))]).await;
        assert_eq!(probe_is_pill_router(&openai_like.url, None).await, RouterProbe::NotPillRouter);
        let refusing = stub(vec![("/v1/models", 401, "", json(serde_json::json!({})))]).await;
        assert_eq!(probe_is_pill_router(&refusing.url, None).await, RouterProbe::Unverified);
        assert_eq!(probe_is_pill_router("http://127.0.0.1:1", None).await, RouterProbe::Unverified, "nothing there");
        assert_eq!(probe_is_pill_router("https://api.openai.com/v1", None).await, RouterProbe::NotPillRouter, "never asked");
        // Kept a minute: asked once.
        let asked = said.seen().len();
        assert_eq!(probe_is_pill_router(&said.url, None).await, RouterProbe::PillRouter);
        assert_eq!(said.seen().len(), asked);
    }

    /// A pill-router that protects `/v1/capabilities` with its key is found
    /// all the same: asked with the key, or through `/v1/models` where it
    /// refuses even that.
    #[tokio::test]
    async fn a_key_protected_pill_router_is_found_with_its_key() {
        use crate::pill_router::tests::stub;
        let json = |v: Value| serde_json::to_vec(&v).unwrap();
        let keyed = stub(vec![
            ("/v1/capabilities|Bearer sk-k", 200, "", json(serde_json::json!({ "service": "pill-router" }))),
            ("/v1/capabilities", 401, "", json(serde_json::json!({}))),
        ])
        .await;
        assert_eq!(probe_is_pill_router(&keyed.url, Some("sk-k")).await, RouterProbe::PillRouter);
        // Asked without its key it does not answer, but it said it is a
        // pill-router at that address: still one (Review 1 P2-2, fail closed).
        assert_eq!(probe_is_pill_router(&keyed.url, None).await, RouterProbe::PillRouter, "without its key: the router it said it is");
        let never_said = stub(vec![("/v1/capabilities", 401, "", json(serde_json::json!({}))), ("/v1/models", 401, "", json(serde_json::json!({})))]).await;
        assert_eq!(probe_is_pill_router(&never_said.url, None).await, RouterProbe::Unverified, "never said it is one, and without its key: not known");
        let models_only = stub(vec![
            ("/v1/capabilities", 401, "", json(serde_json::json!({}))),
            ("/v1/models|Bearer sk-k", 200, "", json(serde_json::json!({ "data": [{ "id": "x", "owned_by": "pill-router" }] }))),
        ])
        .await;
        assert_eq!(probe_is_pill_router(&models_only.url, Some("sk-k")).await, RouterProbe::PillRouter);
        // A public provider behind its key, found to be pill-router: held
        // to the connected one, and, not being it, refused.
        let pr = workspace_router();
        let public = at("https://models.example.com/v1");
        assert_eq!(pill_router_provider_refusal(&public, Some("gpt-6-sol"), None, Some(&pr), Some(RouterProbe::PillRouter)), Some(unverified_router_refusal()));
    }

    /// No answer is kept a short while (never asked again on every turn),
    /// by the key it was asked with: a key changed is asked anew.
    #[tokio::test]
    async fn no_answer_is_kept_a_short_while_by_its_key() {
        use crate::pill_router::tests::stub;
        let down = stub(vec![("/v1/capabilities", 500, "", b"{}".to_vec())]).await;
        assert_eq!(probe_cached(&down.url, Some("old")), None);
        assert_eq!(probe_is_pill_router(&down.url, Some("old")).await, RouterProbe::Unverified);
        let asked = down.seen().len();
        assert_eq!(probe_is_pill_router(&down.url, Some(" old ")).await, RouterProbe::Unverified);
        assert_eq!(down.seen().len(), asked, "kept a while");
        assert_eq!(probe_cached(&down.url, Some("old")), Some(RouterProbe::Unverified));
        assert_eq!(probe_cached(&down.url, Some("new")), None, "another key is asked anew");
        assert_eq!(probe_cached(&down.url, None), None);
    }

    /// A turn's check, from its one read of the record, awaits nothing: a
    /// provider not asked yet is asked off the loop, once for every turn
    /// waiting on it, each told when the answer is kept; then a provider
    /// that says it is pill-router, with none connected, is refused, and one
    /// that says it is OpenAI's is not.
    #[tokio::test]
    async fn a_turn_asks_its_provider_off_the_loop_once_then_fails_closed() {
        use crate::pill_router::tests::stub;
        use pill_proto::api::{AuthMode, HarnessAuth};
        let json = |v: Value| serde_json::to_vec(&v).unwrap();
        let router = stub(vec![("/v1/models", 200, "", json(serde_json::json!({ "data": [{ "id": "gpt-6-sol", "owned_by": "pill-router" }] })))]).await;
        let plain = stub(vec![("/v1/models", 200, "", json(serde_json::json!({ "data": [{ "id": "gpt-6-sol", "owned_by": "openai" }] })))]).await;
        let dir = std::env::temp_dir().join(format!("pill-hub-codex-security-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let provider = |address: &str| {
            account(serde_json::json!({ "name": "Custom", "provider": "api-custom", "address": address, "models": { "gpt-6-sol": "" }, "api": { "preset": "custom", "label": "Custom", "wire": "openai_compatible" } }))
        };
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("codex-security".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Custom".into()) });
        let check = |accounts: &[Account]| turn_check("codex-security", Some("gpt-6-sol"), &routing, accounts, None, &keys);
        let shown = format!("{:?}", TurnCheck::Probe { address: "http://x".into(), key: Some("sk-secret".into()) });
        assert!(!shown.contains("sk-secret") && shown.contains("redacted"), "{shown}");
        let TurnCheck::Probe { address, key } = check(&[provider(&router.url)]) else { panic!("asked first") };
        assert_eq!((address.as_str(), key), (router.url.as_str(), None));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for turn in 0..3 {
            let tx = tx.clone();
            probe_in_background(address.clone(), None, move || {
                let _ = tx.send(turn);
            });
        }
        let mut told: Vec<i32> = Vec::new();
        for _ in 0..3 {
            told.push(rx.recv().await.unwrap());
        }
        told.sort_unstable();
        assert_eq!(told, [0, 1, 2], "every turn waiting is told");
        assert_eq!(router.paths(), ["/v1/capabilities", "/v1/models"], "asked once for all of them");
        assert!(matches!(check(&[provider(&router.url)]), TurnCheck::Refuse(why) if why.starts_with("AntigravityModelBlocked: ")));
        probe_is_pill_router(&plain.url, None).await;
        assert_eq!(check(&[provider(&plain.url)]), TurnCheck::Allow);
        assert_eq!(turn_check("codex", Some("gemini-4-neon"), &routing, &[provider(&router.url)], None, &keys), TurnCheck::Allow, "Codex is not held to it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A provider on a private network that gives no answer defers a turn it
    /// would otherwise run, never refuses it for good; what no answer could
    /// change is refused all the same, and one that has said it is
    /// pill-router is refused through its silence.
    #[test]
    fn a_turn_whose_provider_gives_no_answer_is_deferred_not_refused() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let dir = std::env::temp_dir().join(format!("pill-hub-codex-security-defer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let address = "http://10.9.8.7:4321/v1";
        let accounts = [account(serde_json::json!({ "name": "Custom", "provider": "api-custom", "address": address, "models": { "gpt-6-sol": "", "house": "gemini-4-neon" }, "api": { "preset": "custom", "label": "Custom", "wire": "openai_compatible" } }))];
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("codex-security".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Custom".into()) });
        let check = |model: &str| turn_check("codex-security", Some(model), &routing, &accounts, None, &keys);
        assert_eq!(remember_probe(address, None, RouterProbe::Unverified), RouterProbe::Unverified);
        assert_eq!(check("gpt-6-sol"), TurnCheck::Defer(unverified_router_refusal()));
        assert!(matches!(check("house"), TurnCheck::Refuse(why) if why == model_refusal()), "served as a Gemini model: no answer lifts that");
        assert!(matches!(check("gemini-4-neon"), TurnCheck::Refuse(_)));
        remember_probe(address, None, RouterProbe::NotPillRouter);
        assert_eq!(check("gpt-6-sol"), TurnCheck::Allow, "it answered");
        remember_probe(address, None, RouterProbe::PillRouter);
        remember_probe(address, None, RouterProbe::Unverified);
        assert!(matches!(check("gpt-6-sol"), TurnCheck::Refuse(_)), "a pill-router that is not the connected one, silent or not");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A provider at an address that cannot be read is asked first, as any
    /// other: a turn on it waits through no answer, told its address cannot
    /// be read, and starts only once it has said it is no pill-router.
    #[test]
    fn a_turn_whose_providers_address_cannot_be_read_is_asked_then_deferred() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let dir = std::env::temp_dir().join(format!("pill-hub-codex-security-unread-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        keys.put_secret("api:custom", "sk-unread", 1).unwrap();
        let mut routing = pill_proto::Routing::default();
        routing.harnesses.insert("codex-security".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Custom".into()) });
        for address in ["http://127.0.0.1:99999/v1", "https://[::1]junk"] {
            let accounts = [account(serde_json::json!({ "name": "Custom", "provider": "api-custom", "address": address, "credential": "api:custom", "models": { "gpt-6-sol": "" }, "api": { "preset": "custom", "label": "Custom", "wire": "openai_compatible" } }))];
            let check = || turn_check("codex-security", Some("gpt-6-sol"), &routing, &accounts, None, &keys);
            assert_eq!(check(), TurnCheck::Probe { address: address.into(), key: Some("sk-unread".into()) });
            remember_probe(address, Some("sk-unread"), RouterProbe::Unverified);
            assert_eq!(check(), TurnCheck::Defer(unreadable_address_refusal()), "{address}");
            remember_probe(address, Some("sk-unread"), RouterProbe::NotPillRouter);
            assert_eq!(check(), TurnCheck::Allow, "{address}: it answered");
            remember_probe(address, Some("sk-unread"), RouterProbe::PillRouter);
            assert_eq!(check(), TurnCheck::Refuse(unreadable_address_refusal()), "{address}: it said it is one");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A provider that said it is pill-router stays one through no answer,
    /// however long (no time window to fail open on), by any key at its root
    /// (a key rotated is no new provider); only an answer that it is not
    /// clears that, for every key. One never confirmed is unverified.
    #[test]
    fn a_pill_router_verdict_holds_through_silence_until_it_says_it_is_not() {
        let address = "http://sticky.example.test:9/v1";
        let (root, _) = probe_of(address, None);
        let (old_key, new_key) = (probe_key(&root, Some("sk-old")), probe_key(&root, Some("sk-new")));
        assert_eq!(keep_probe(old_key.clone(), RouterProbe::PillRouter), RouterProbe::PillRouter);
        for _ in 0..3 {
            assert_eq!(keep_probe(old_key.clone(), RouterProbe::Unverified), RouterProbe::PillRouter, "no answer, again and again");
        }
        assert_eq!(keep_probe(new_key.clone(), RouterProbe::Unverified), RouterProbe::PillRouter, "a key rotated is the same router");
        assert_eq!(probe_cached_at(address, Some("sk-another")), Some(RouterProbe::PillRouter), "read by its address first");
        assert_eq!(probe_cached(address, Some("sk-another")), None);
        // It says it is not: cleared for every key at its root.
        assert_eq!(keep_probe(new_key.clone(), RouterProbe::NotPillRouter), RouterProbe::NotPillRouter);
        assert_eq!(keep_probe(old_key.clone(), RouterProbe::Unverified), RouterProbe::Unverified, "no longer held to be one");
        assert_eq!(keep_probe(new_key, RouterProbe::Unverified), RouterProbe::Unverified);
        let never = probe_key("http://never.example.test:9", None);
        assert_eq!(keep_probe(never, RouterProbe::Unverified), RouterProbe::Unverified);
    }

    /// Read with no key, a provider found to be pill-router by any key
    /// it was asked with is one; else what asking it with no key found.
    #[test]
    fn a_probe_is_read_by_address_whatever_key_it_was_asked_with() {
        let address = "http://Keyed.Example.test:9/v1/";
        assert_eq!(probe_cached_at(address, None), None);
        remember_probe("http://keyed.example.test:9", Some("sk-k"), RouterProbe::PillRouter);
        assert_eq!(probe_cached(address, None), None, "not with no key");
        assert_eq!(probe_cached_at(address, None), Some(RouterProbe::PillRouter));
        remember_probe("http://plain.example.test:9", None, RouterProbe::NotPillRouter);
        assert_eq!(probe_cached_at("http://plain.example.test:9/v1", None), Some(RouterProbe::NotPillRouter));
        assert_eq!(probe_cached_at("https://api.openai.com/v1", None), Some(RouterProbe::NotPillRouter));
    }

    /// A turn on the connected pill-router's own address, or asking for a
    /// model refused whatever the provider says, is judged with nothing
    /// asked; a Google provider chosen for it is refused though it fits
    /// nothing.
    #[test]
    fn a_turn_asks_nothing_where_the_answer_could_not_change_it() {
        use pill_proto::api::{AuthMode, HarnessAuth};
        let dir = std::env::temp_dir().join(format!("pill-hub-codex-security-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let provider = |name: &str, address: &str| {
            account(serde_json::json!({ "name": name, "provider": "api-custom", "address": address, "models": { "gpt-6-sol": "" }, "api": { "preset": "custom", "label": name, "wire": "openai_compatible" } }))
        };
        let on = |name: &str| {
            let mut routing = pill_proto::Routing::default();
            routing.harnesses.insert("codex-security".into(), HarnessAuth { mode: AuthMode::Api, provider: Some(name.into()) });
            routing
        };
        let pr = workspace_router();
        let own = [provider("Own", "http://127.0.0.1:8317/v1")];
        let check = |model: Option<&str>, routing: &pill_proto::Routing, accounts: &[Account]| turn_check("codex-security", model, routing, accounts, Some(&pr), &keys);
        assert_eq!(check(Some("gpt-6-sol"), &on("Own"), &own), TurnCheck::Allow, "pill-router's own address: never asked");
        assert!(matches!(check(Some("gpt-oss-120b"), &on("Own"), &own), TurnCheck::Refuse(_)));
        let unasked = [provider("Far", "http://far.example.test:7/v1")];
        for model in ["gemini-4-neon", "agy_gpt-6-sol", " "] {
            assert!(matches!(check(Some(model), &on("Far"), &unasked), TurnCheck::Refuse(_)), "{model:?}");
        }
        assert!(matches!(check(Some("gpt-6-sol"), &on("Far"), &unasked), TurnCheck::Probe { .. }), "a model it may run: asked");
        assert!(matches!(check(None, &on("Far"), &unasked), TurnCheck::Probe { .. }), "its default: asked");
        let google = [provider("Google", "https://generativelanguage.googleapis.com/v1beta/openai")];
        assert!(matches!(check(Some("gpt-6-sol"), &on("Google"), &google), TurnCheck::Refuse(why) if why.starts_with("AntigravityModelBlocked: ")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn antigravity_google_and_gemini_accounts_are_blocked_and_openai_ones_are_not() {
        let blocked = [
            account(serde_json::json!({ "name": "Antigravity", "provider": "google-antigravity", "kind": "sign_in" })),
            account(serde_json::json!({ "name": "g", "provider": "google" })),
            account(serde_json::json!({ "name": "g", "provider": "api-custom", "address": "https://generativelanguage.googleapis.com/v1beta/openai" })),
            account(serde_json::json!({ "name": "g", "format": "gemini" })),
            account(serde_json::json!({ "name": "my antigravity pool" })),
            account(serde_json::json!({ "name": "lease", "leased": true })),
        ];
        for a in &blocked {
            assert!(account_blocked(a), "{}", a.name);
            assert!(account_blocked_reason(a).is_some_and(|why| why.starts_with(ANTIGRAVITY_MODEL_BLOCKED)), "{}", a.name);
        }
        let openai = account(serde_json::json!({ "name": "OpenAI" }));
        let chatgpt = account(serde_json::json!({ "name": "ChatGPT", "provider": "codex", "kind": "sign_in", "address": "https://chatgpt.com" }));
        assert_eq!(chatgpt.kind, AccountKind::SignIn);
        assert!(!account_blocked(&openai) && !account_blocked(&chatgpt));
        assert_eq!(account_blocked_reason(&openai), None);
    }

    #[test]
    fn a_codex_security_seat_keeps_no_blocked_account_and_pill_routers_responses_view_alone() {
        let accounts = vec![
            account(serde_json::json!({ "name": "OpenAI" })),
            account(serde_json::json!({ "name": "Antigravity", "provider": "google-antigravity", "kind": "sign_in" })),
            account(serde_json::json!({ "name": "Gemini key", "provider": "api-custom", "format": "gemini" })),
        ];
        let all: Vec<String> = ["Antigravity", "Gemini key", "OpenAI", "pill-router:anthropic", "pill-router:antigravity", "pill-router:openai-chat", "pill-router:openai-responses"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert_eq!(eligible_for(Some("codex-security"), all.clone(), &accounts), ["OpenAI", "pill-router:openai-responses"]);
        assert_eq!(eligible_for(Some("Codex Security"), all.clone(), &accounts), ["OpenAI", "pill-router:openai-responses"]);
        assert_eq!(eligible_for(Some("codex"), all.clone(), &accounts), all, "Codex is not narrowed");
        assert_eq!(eligible_for(None, all.clone(), &accounts), all);
    }

    fn routed(id: &str, wires: &[PillRouterWire], harnesses: &[&str]) -> PillRouterModel {
        PillRouterModel {
            id: id.into(),
            aliases: Vec::new(),
            wires: wires.to_vec(),
            harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(),
            available: true,
            http_tools_supported: true,
            enabled: true,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        }
    }

    #[test]
    fn pill_router_lists_codex_models_for_codex_security_and_never_a_blocked_one() {
        let mut models = vec![
            routed("gpt-6-sol", &[OpenaiResponses, OpenaiChat], &["codex", "opencode"]),
            routed("gpt-6-chat", &[OpenaiChat], &["codex", "codex-security"]),
            routed("gemini-4-neon", &[AntigravityGrant, OpenaiResponses], &["antigravity", "codex-security"]),
            routed("gpt-house", &[OpenaiResponses, AntigravityGrant], &["codex"]),
            routed("gpt-oss-120b", &[OpenaiResponses], &["opencode", "codex-security"]),
            routed("gpt-6-free", &[OpenaiResponses], &[]),
        ];
        let mut old = models.clone();
        pill_router_models(&mut models, true);
        let of = |id: &str| models.iter().find(|m| m.id == id).unwrap().harnesses.clone();
        assert_eq!(of("gpt-6-sol"), ["codex", "opencode", "codex-security"]);
        assert_eq!(of("gpt-6-chat"), ["codex"], "chat completions alone: never Codex Security's");
        assert_eq!(of("gemini-4-neon"), ["antigravity"]);
        assert_eq!(of("gpt-house"), ["codex"], "leased by Antigravity's broker");
        assert_eq!(of("gpt-oss-120b"), ["opencode"], "not OpenAI's own family");
        assert!(of("gpt-6-free").is_empty(), "naming none, it runs where its family says");
        for m in &models {
            assert_eq!(api::pill_router_model_runs_in(CODEX_SECURITY, m), m.id == "gpt-6-sol" || m.id == "gpt-6-free", "{}", m.id);
        }
        // A model named for Codex Security alone is dropped, never left
        // naming no harness (open to every harness of its maker).
        let mut alone = vec![routed("gemini-4-pro", &[OpenaiResponses], &["codex-security"])];
        pill_router_models(&mut alone, true);
        assert!(alone.is_empty());
        // From before `/v1/capabilities`: nothing for Codex Security.
        pill_router_models(&mut old, false);
        assert!(old.iter().all(|m| !m.harnesses.iter().any(|h| is_codex_security(h))));
        assert_eq!(old.iter().find(|m| m.id == "gpt-6-sol").unwrap().harnesses, ["codex", "opencode"]);
        assert!(old.iter().all(|m| m.id != "gpt-oss-120b" || m.harnesses == ["opencode"]));
    }

    #[test]
    fn every_effort_codex_security_takes_is_known() {
        assert_eq!(api::known_efforts(EFFORTS.iter().copied()), EFFORTS);
    }

    #[test]
    fn the_cyber_access_program_is_read_and_carried_as_the_responses_api_names_it() {
        assert_eq!(CyberAccessProgram::parse("").unwrap(), CyberAccessProgram::Standard);
        assert_eq!(CyberAccessProgram::parse(" Daybreak-Blue ").unwrap(), CyberAccessProgram::DaybreakBlue);
        assert_eq!(CyberAccessProgram::parse("daybreak_red").unwrap(), CyberAccessProgram::DaybreakRed);
        assert!(CyberAccessProgram::parse("daybreak_green").is_err());
        assert_eq!(CyberAccessProgram::Standard.access_programs(), None);
        assert_eq!(CyberAccessProgram::DaybreakRed.access_programs(), Some(serde_json::json!({ "cyber": "daybreak_red" })));
        assert_eq!(serde_json::to_value(CyberAccessProgram::DaybreakBlue).unwrap(), "daybreak_blue");
    }

    #[test]
    fn no_key_and_no_telemetry_reach_a_run() {
        for key in ["OPENAI_API_KEY", "CODEX_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"] {
            assert!(SCRUB.contains(&key), "{key}");
        }
        assert!(TELEMETRY_ENV.contains(&("OTEL_SDK_DISABLED", "1")) && TELEMETRY_ENV.contains(&("DO_NOT_TRACK", "1")) && TELEMETRY_ENV.contains(&("CODEX_SECURITY_TELEMETRY", "0")));
        for line in ["check_for_update_on_startup = false", "[analytics]\nenabled = false", "[feedback]\nenabled = false", "[otel]\nexporter = \"none\"\nlog_user_prompt = false"] {
            assert!(TELEMETRY_CONFIG_TOML.contains(line), "{line}");
        }
        let provider = gateway_provider_toml("http://127.0.0.1:4100/");
        for line in ["model_provider = \"pill\"", "base_url = \"http://127.0.0.1:4100/v1\"", "wire_api = \"responses\"", "env_key = \"PILL_MODEL_KEY\"", "requires_openai_auth = false"] {
            assert!(provider.lines().any(|l| l == line), "{line} in {provider}");
        }
        assert!(!gateway_provider_toml("http://x").contains("sk-"), "never a key on disk");
    }

    fn thread() -> ThreadId {
        "thr_01M9TMJKSQ160JH95HKR810MPF".parse().unwrap()
    }

    fn node() -> NodeId {
        "nod_01M9TMJKSQ160JH95HKR810MPF".parse().unwrap()
    }

    const DIR: &str = "/data/threads/thr_01M9TMJKSQ160JH95HKR810MPF/codex-security-out/run-7";

    fn files(paths: &[&str]) -> Vec<ScanFile> {
        paths.iter().map(|p| ScanFile::named(p)).collect()
    }

    fn run_at<'a>(dir: &'a str, thread: &'a ThreadId, folder: Option<&'a str>, run_id: &'a str) -> ScanAt<'a> {
        ScanAt { dir, thread, thread_folder: folder, run_id }
    }

    #[test]
    fn a_sealed_scan_is_read_with_its_canonical_artifacts_report_first() {
        let findings = serde_json::json!({ "findings": [{ "severity": "Critical" }, { "severity": "high" }, { "severity": "high" }, { "severity": "moderate" }, { "severity": "low" }, {}] });
        let mut present = files(&["coverage.json", "./findings.json", "artifacts/01_context/threat_model.md", "scan-manifest.json", "out/b.sarif", "out/A.SARIF.json", "../x.sarif"]);
        let hash = "AB".repeat(32);
        present.push(ScanFile { path: "report.md".into(), sha256: Some(hash.clone()), bytes: Some(2048) });
        let t = thread();
        let scan = SealedScan::read(run_at(DIR, &t, None, "run-7"), ScanStatus::Completed, &present, Some(&findings), true).unwrap();
        let files: Vec<&str> = scan.artifacts.iter().map(|a| a.file.as_str()).collect();
        assert_eq!(files, ["report.md", "findings.json", "artifacts/01_context/threat_model.md", "coverage.json", "out/A.SARIF.json"]);
        assert_eq!((scan.artifacts[0].sha256.as_deref(), scan.artifacts[0].bytes), (Some(hash.to_ascii_lowercase().as_str()), Some(2048)));
        assert_eq!(scan.counts, SeverityCounts { critical: 1, high: 2, medium: 1, low: 1, info: 1 });
        assert_eq!(SeverityCounts::of_findings(&serde_json::json!([{ "severity": "HIGH" }])).high, 1, "a bare list too");
    }

    #[test]
    fn a_scan_is_read_only_from_its_own_threads_folder_or_codex_securitys_home_fallback() {
        let t = thread();
        let report = files(&["report.md"]);
        let read = |dir: &str, folder: Option<&str>, run: &str| SealedScan::read(run_at(dir, &t, folder, run), ScanStatus::Completed, &report, None, false);
        assert!(read(DIR, None, "run-7").is_ok());
        assert!(read("/work/t1/codex-security-out/run-7", Some("/work/t1/"), "run-7").is_ok(), "its thread's own folder");
        assert!(read("/home/.pill/homes/codex-security/out/thr_01M9TMJKSQ160JH95HKR810MPF/run-7", None, "run-7").is_ok(), "the home fallback");
        for (dir, folder, run) in [
            ("/repo/codex-security-out/run-7", None, "run-7"),
            ("/work/t2/codex-security-out/run-7", Some("/work/t1"), "run-7"),
            ("/data/threads/thr_OTHER/codex-security-out/run-7", None, "run-7"),
            ("/home/out/thr_OTHER/run-7", None, "run-7"),
            ("/data/threads/thr_01M9TMJKSQ160JH95HKR810MPF/codex-security-out/../run-7", None, "run-7"),
            ("data/threads/thr_01M9TMJKSQ160JH95HKR810MPF/codex-security-out/run-7", None, "run-7"),
            (DIR, None, "run-8"),
            (DIR, None, "../run-7"),
        ] {
            assert!(read(dir, folder, run).is_err(), "{dir} {run}");
        }
        assert!(SealedScan::read(run_at(DIR, &t, None, "run-7"), ScanStatus::Completed, &files(&["findings.json"]), None, false).is_err(), "no report");
        let failed = SealedScan::read(run_at(DIR, &t, None, "run-7"), ScanStatus::Failed, &files(&["findings.json"]), None, false).unwrap();
        assert_eq!(failed.artifacts.len(), 1);
        assert!(failed.notice_text().contains("Deliverables"));
        let bare = SealedScan::read(run_at(DIR, &t, None, "run-7"), ScanStatus::Failed, &[], None, false).unwrap();
        assert_eq!(bare.notice_text(), "Security scan failed before sealing any artifacts.");
    }

    /// A Windows node's scan is read with `/` between its parts, from a
    /// drive's root or a share's, and held to its thread's folder all the
    /// same: never one that climbs out, nor one that is not whole.
    #[test]
    fn a_windows_scan_is_read_by_its_own_folder_and_never_one_that_climbs_out() {
        let t = thread();
        let report = files(&["report.md", r"artifacts\01_context\threat_model.md", r"sarif\results.sarif"]);
        let read = |dir: &str, folder: Option<&str>| SealedScan::read(run_at(dir, &t, folder, "run-7"), ScanStatus::Completed, &report, None, false);
        let own = format!(r"C:\Users\me\.pill\threads\{t}\codex-security-out\run-7");
        let scan = read(&own, None).unwrap();
        assert_eq!(scan.dir, format!("C:/Users/me/.pill/threads/{t}/codex-security-out/run-7"));
        assert!(scan.artifacts.iter().any(|a| a.file == "artifacts/01_context/threat_model.md"));
        assert!(scan.artifacts.iter().any(|a| a.file == "sarif/results.sarif"));
        assert!(read(r"D:\work\t1\codex-security-out\run-7", Some(r"D:\work\t1\")).is_ok(), "its thread's own folder");
        assert!(read(&format!(r"\\server\share\homes\codex-security\out\{t}\run-7"), None).is_ok(), "a share's home fallback");
        for (dir, folder) in [
            (format!(r"C:\Users\me\.pill\threads\{t}\codex-security-out\..\run-7"), None),
            (format!(r"C:\Users\me\.pill\threads\{t}\.\codex-security-out\run-7"), None),
            (format!(r"threads\{t}\codex-security-out\run-7"), None),
            (format!(r"C:threads\{t}\codex-security-out\run-7"), None),
            (r"D:\work\t2\codex-security-out\run-7".to_owned(), Some(r"D:\work\t1")),
            (r"C:\Users\me\.pill\threads\thr_OTHER\codex-security-out\run-7".to_owned(), None),
        ] {
            assert!(read(&dir, folder).is_err(), "{dir}");
        }
        let climbing = files(&["report.md", r"..\..\escape.sarif"]);
        let scan = SealedScan::read(run_at(&own, &t, None, "run-7"), ScanStatus::Completed, &climbing, None, false).unwrap();
        assert!(scan.artifacts.iter().all(|a| !a.file.contains("..")), "{:?}", scan.artifacts);
    }

    #[test]
    fn a_routines_scan_registers_its_deliverables_and_posts_one_notice() {
        let findings = serde_json::json!([{ "severity": "critical" }, { "severity": "high" }]);
        let t = thread();
        let scan = SealedScan::read(run_at(DIR, &t, None, "run-7"), ScanStatus::Completed, &files(&["report.md", "findings.json"]), Some(&findings), true).unwrap();
        let commands = scan.commands(&thread(), &node(), None);
        assert_eq!(commands.len(), 3);
        let Command::DeliverableRegister(report) = &commands[0].1 else { panic!("the report first") };
        assert_eq!(report.thread.as_ref(), Some(&thread()));
        assert_eq!(report.media_type.as_deref(), Some("text/markdown"));
        assert_eq!(report.name.as_deref(), Some("Security scan run-7 · report"));
        assert_eq!(report.source, Some(DeliverableSource::Node { node: node(), place: None, path: format!("{DIR}/report.md") }));
        let Command::NoticePost(notice) = &commands[2].1 else { panic!("then the notice") };
        assert_eq!(notice.key.as_deref(), Some(format!("codex-security-scan:{}:run-7", thread()).as_str()));
        assert!(notice.text.contains("1 critical, 1 high, 0 medium"), "{}", notice.text);
        let ids: std::collections::HashSet<&str> = commands.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids.len(), commands.len(), "each command under an id of its own");
        let watched = SealedScan { scheduled: false, ..scan };
        assert!(watched.notice(&thread()).is_none() && watched.commands(&thread(), &node(), None).len() == 2, "a scan watched in its thread posts no notice");
    }
}
