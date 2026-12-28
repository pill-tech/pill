//! An account's models, asked of its subscription: never a list kept in
//! Pill, so a model Claude Code, Codex or Antigravity starts offering is offered here the next time the hub asks.
//!
//! - Claude: `GET {origin}/v1/models`, with the sign-in's token and the
//!   headers Claude Code sends.
//! - Codex: `GET {address}/models?client_version=…`, as the Codex CLI.
//! - Antigravity: Cloud Code's `fetchAvailableModels` (`quota.models`),
//!   with the account's project.
//! - OpenCode: its console's config (`GET /console/api/v2/config`, with the
//!   org), which names the providers the account may use (`opencode-go`
//!   with a Go plan, `opencode`) and the models of each it turned off,
//!   over models.dev's public catalog (`GET https://models.dev/api.json`,
//!   asked with no token and no org, read up to [`MODELS_DEV_MOST`] and
//!   kept for [`MODELS_DEV_FOR`]). Each model is offered as
//!   `<provider>/<model>`, as OpenCode itself names it.
//! - Muse Code: Meta's list (`GET {origin}/muse-code/models`), asked for
//!   with the API key the hub minted with the sign-in (never the sign-in's
//!   own token) and Muse Code's user agent; the key refused, it is minted
//!   again once and asked again. What each model can do is read from
//!   Meta's own word on it (`metadata["muse-code"]`), and the models Meta
//!   hides (its image models, contributors' builds) are hidden.
//!
//! The token goes only to the provider's own hosts. What is found goes to
//! the record as `hub.models_discovered`, which indexes it in the
//! account's catalog with what each model can do. The hub asks when an
//! account is signed in, every [`pill_proto::catalog::DISCOVER_EVERY_MS`]
//! after, when a member asks (`account.discover_models`), and when a
//! harness is added or upgraded.

use std::collections::BTreeMap;

use http_body_util::Full;
use hyper::body::Bytes;
use pill_gateway::hub::{AccountView, Credentials};
use pill_proto::catalog::FoundModel;
use pill_proto::command::ModelsDiscovered;
use pill_proto::Command;
use serde_json::Value;

use super::{post, redeem, Posted, WITHIN};
use crate::clock::Clock;
use crate::gateway::Feed;
use crate::oauth::call;
use crate::providers::Descriptor;
use crate::record::Record;

/// The Codex CLI version the models are asked for as, and the one Codex
/// calls name in their user agent ([`redeem::codex_headers`]).
/// Older versions are not shown the newest models or efforts
/// (`gpt-6.3-astra` needs 0.176.0; its `persistent` effort 0.179.0).
pub(crate) const CODEX_CLIENT_VERSION: &str = "0.180.0";
/// Cloud Code's list of models, where the descriptor names none.
const FETCH_AVAILABLE: &str = "/v1internal:fetchAvailableModels";
/// Meta's list of Muse Code's models, where the descriptor names none.
const MUSE_MODELS: &str = "/muse-code/models";
/// How far ahead of its lapse a Muse Code key is minted again before its
/// models are asked for with it.
const MUSE_KEY_AHEAD_MS: pill_proto::Millis = 60_000;

/// Whether the hub asks this provider for its models.
pub fn lists_models(descriptor: &Descriptor) -> bool {
    descriptor.quota.as_ref().is_some_and(|q| matches!(q.kind.as_str(), "claude" | "codex" | "antigravity" | "opencode" | "muse"))
}

/// models.dev's public catalog, where `PILL_MODELS_DEV_URL` names no other.
pub const MODELS_DEV_URL: &str = "https://models.dev/api.json";
/// The most of models.dev's catalog read: some 7 MB now, room to grow.
pub const MODELS_DEV_MOST: usize = 16 * 1024 * 1024;
/// How long a catalog read is kept before it is read again.
pub const MODELS_DEV_FOR: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// How long a read of it may take.
const MODELS_DEV_WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

/// Where models.dev's catalog is read: `PILL_MODELS_DEV_URL` where it names
/// an HTTPS address (or this machine's, for a stand-in), else models.dev.
pub fn models_dev_url() -> String {
    std::env::var("PILL_MODELS_DEV_URL").ok().map(|u| u.trim().to_owned()).filter(|u| catalog_address_ok(u)).unwrap_or_else(|| MODELS_DEV_URL.to_owned())
}

/// Whether a catalog may be read at `url`: HTTPS, or plain HTTP to this
/// machine alone; never with a user in it.
fn catalog_address_ok(url: &str) -> bool {
    let Ok(uri) = url.parse::<hyper::Uri>() else { return false };
    let Some(authority) = uri.authority() else { return false };
    if authority.as_str().contains('@') {
        return false;
    }
    let host = authority.host().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    match uri.scheme_str() {
        Some("https") => !host.is_empty(),
        Some("http") => loopback,
        _ => false,
    }
}

/// What is kept of one catalog read: when, the providers it was cut to
/// (each one asked for, whether the catalog had it or not), and those
/// providers' part of it alone.
struct KeptCatalog {
    at: std::time::Instant,
    providers: std::collections::BTreeSet<String>,
    catalog: std::sync::Arc<Value>,
}

/// The catalogs read, by address.
type Catalogs = std::sync::Mutex<BTreeMap<String, KeptCatalog>>;

/// The part of a catalog kept: OpenCode's own providers (`opencode*`) and
/// those `wanted`, never the hundreds of others (tens of MB parsed). The
/// providers it was cut to come with it.
fn cut_catalog(catalog: &serde_json::Map<String, Value>, wanted: &[String]) -> (std::collections::BTreeSet<String>, Value) {
    let mut providers: std::collections::BTreeSet<String> = wanted.iter().cloned().collect();
    providers.extend(catalog.keys().filter(|k| k.starts_with("opencode")).cloned());
    let kept: serde_json::Map<String, Value> = catalog.iter().filter(|(k, _)| providers.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
    (providers, Value::Object(kept))
}

/// The catalogs read, by address, and when.
fn catalogs() -> &'static Catalogs {
    static KEPT: std::sync::OnceLock<Catalogs> = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// models.dev's whole catalog at `url`, as it answers: a public read with
/// no token and nothing of an account, and no user agent but the one given.
pub(crate) async fn models_dev_answer(client: &crate::decisions::Https, url: &str, user_agent: Option<&str>) -> Result<Bytes, String> {
    if !catalog_address_ok(url) {
        return Err("models.dev's catalog is read over HTTPS only".into());
    }
    let mut request = hyper::Request::get(url).header("accept", "application/json");
    if let Some(agent) = user_agent {
        request = request.header("user-agent", agent);
    }
    let request = request.body(Full::new(Bytes::new())).map_err(|_| "models.dev cannot be asked".to_owned())?;
    let (status, answer) = crate::oauth::call_capped(client, request, MODELS_DEV_WITHIN, MODELS_DEV_MOST).await?;
    if !(200..300).contains(&status) {
        return Err(format!("models.dev answered {status}"));
    }
    Ok(answer)
}

/// models.dev's catalog at `url`, cut to OpenCode's own providers and
/// those `wanted`: as read in the last [`MODELS_DEV_FOR`] where that read
/// was cut to every one wanted, else read now. A public read: no token, no
/// org, nothing of the account is sent, only OpenCode's user agent.
pub(crate) async fn models_dev(client: &crate::decisions::Https, url: &str, user_agent: Option<&str>, wanted: &[String]) -> Result<std::sync::Arc<Value>, String> {
    if let Some(kept) = catalogs().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(url) {
        if kept.at.elapsed() < MODELS_DEV_FOR && wanted.iter().all(|w| kept.providers.contains(w)) {
            return Ok(kept.catalog.clone());
        }
    }
    let answer = models_dev_answer(client, url, user_agent).await?;
    let catalog: Value = serde_json::from_slice(&answer).map_err(|_| "models.dev answered with no JSON".to_owned())?;
    let Value::Object(whole) = catalog else { return Err("models.dev's catalog is not a JSON object".into()) };
    // Only what is wanted is kept; the rest is let go at once.
    let (providers, cut) = cut_catalog(&whole, wanted);
    drop(whole);
    let catalog = std::sync::Arc::new(cut);
    catalogs().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(url.to_owned(), KeptCatalog { at: std::time::Instant::now(), providers, catalog: catalog.clone() });
    Ok(catalog)
}

/// An OpenCode account's models: its console's config, with the org, over
/// models.dev's catalog at `catalog_url`.
pub(crate) async fn ask_opencode(client: &crate::decisions::Https, descriptor: &Descriptor, address: &str, access: &str, org: Option<&str>, catalog_url: &str) -> Result<Vec<FoundModel>, String> {
    let base = super::opencode::base_of(descriptor, address)?;
    let path = descriptor.quota.as_ref().and_then(|q| q.models.clone()).filter(|p| !p.trim().is_empty()).unwrap_or_else(|| super::opencode::CONFIG_PATH.to_owned());
    let (status, config) = super::opencode::get(client, &format!("{base}{path}"), &super::opencode::headers(descriptor, access, org, "x-org-id")).await?;
    match status {
        200..=299 => {}
        401 | 403 => return Err("its models were refused to this sign-in".into()),
        status => return Err(format!("its config answered {status}")),
    }
    let config = config.ok_or("its config came back with no JSON")?;
    let catalog = models_dev(client, catalog_url, descriptor.user_agent().as_deref(), &opencode_providers(&config)).await?;
    Ok(from_opencode(&config, &catalog))
}

/// The providers an OpenCode config names, in the order they are offered:
/// `opencode-go` first, then `opencode`, then any other by name; just
/// `opencode` where it names none.
fn opencode_providers(config: &Value) -> Vec<String> {
    let mut named: Vec<String> = config.get("providers").and_then(Value::as_object).map(|p| p.keys().cloned().collect()).unwrap_or_default();
    if named.is_empty() {
        return vec![super::opencode::FREE.to_owned()];
    }
    let rank = |p: &str| match p {
        super::opencode::GO => 0,
        super::opencode::FREE => 1,
        _ => 2,
    };
    named.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    named
}

/// The efforts a models.dev entry offers (`reasoning_options` of the
/// `effort` type, a list or one), known ones alone.
fn models_dev_efforts(m: &Value) -> Vec<String> {
    let options: Vec<&Value> = match m.get("reasoning_options") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(one @ Value::Object(_)) => vec![one],
        _ => Vec::new(),
    };
    let said: Vec<&str> = options
        .into_iter()
        .filter(|o| o.get("type").and_then(Value::as_str) == Some("effort"))
        .flat_map(|o| o.get("values").and_then(Value::as_array).into_iter().flatten())
        .filter_map(|v| v.as_str().or_else(|| v.get("value").and_then(Value::as_str)))
        .collect();
    pill_proto::api::known_efforts(said)
}

/// An OpenCode config over models.dev's catalog: each model of each
/// provider the config names, as models.dev lists it, but those the config
/// turned off (`disabled: true`). Named `<provider>/<model>`.
pub fn from_opencode(config: &Value, catalog: &Value) -> Vec<FoundModel> {
    let mut found: Vec<FoundModel> = Vec::new();
    for provider in opencode_providers(config) {
        let Some(models) = catalog.get(&provider).and_then(|p| p.get("models")).and_then(Value::as_object) else { continue };
        let overlay = config.get("providers").and_then(|p| p.get(&provider)).and_then(|p| p.get("models"));
        // By id, whatever order the catalog's JSON kept.
        let mut entries: Vec<(&String, &Value)> = models.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        for (key, m) in entries {
            let model_id = text(m, &["id"]).unwrap_or_else(|| key.clone());
            let off = |id: &str| overlay.and_then(|o| o.get(id)).and_then(|o| o.get("disabled")).and_then(Value::as_bool) == Some(true);
            if model_id.is_empty() || off(&model_id) || off(key) {
                continue;
            }
            let id = format!("{provider}/{model_id}");
            if found.iter().any(|f| f.id == id) {
                continue;
            }
            let modalities: Vec<&str> = m.pointer("/modalities/input").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let vision = m.get("attachment").and_then(Value::as_bool).map(|a| a || modalities.contains(&"image")).or_else(|| (!modalities.is_empty()).then(|| modalities.contains(&"image")));
            // PDFs, audio and video as models.dev lists them alone:
            // `attachment` says nothing of which.
            let media = pill_proto::catalog::media_said(modalities.iter().copied(), false);
            found.push(FoundModel {
                name: id.clone(),
                id,
                display_name: text(m, &["name"]),
                context_window: m.pointer("/limit/context").and_then(Value::as_u64).filter(|n| *n > 0),
                max_output_tokens: m.pointer("/limit/output").and_then(Value::as_u64).filter(|n| *n > 0),
                supports_tools: m.get("tool_call").and_then(Value::as_bool),
                supports_reasoning: m.get("reasoning").and_then(Value::as_bool),
                supports_vision: vision,
                supports_pdf: media.pdf,
                supports_audio: media.audio,
                supports_video: media.video,
                small_fast: small_said(m),
                efforts: models_dev_efforts(m),
                no_efforts: false,
                speeds: Vec::new(),
            });
        }
    }
    found
}

/// Asks an account's subscription for its models, and tells the record
/// what it listed or why it could not.
pub async fn discover(feed: &Feed, record: &Record, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor) {
    let result = ask(feed, clock, account, descriptor).await;
    let (models, hidden, error) = match result {
        Ok((models, _)) if models.is_empty() => (Vec::new(), Vec::new(), Some("it listed no models".to_owned())),
        Ok((models, hidden)) => (models, hidden, None),
        Err(why) => (Vec::new(), Vec::new(), Some(why)),
    };
    if let Some(why) = &error {
        eprintln!("pill-hub: the models of `{}` could not be read: {why}", account.name);
    }
    let id = format!("models:{}:{}", account.name, uuid_ish());
    let command = Command::HubModelsDiscovered(ModelsDiscovered { account: account.name.clone(), models, error, hidden });
    if let Err(err) = record.hub(id, command).await {
        eprintln!("pill-hub: the models found for `{}` could not be written: {err}", account.name);
    }
}

fn uuid_ish() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{at:x}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// What the subscription listed, and the names of those it hides from its
/// pickers (Codex's and Meta's say so).
async fn ask(feed: &Feed, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor) -> Result<(Vec<FoundModel>, Vec<String>), String> {
    let Some(quota) = descriptor.quota.clone() else { return Err("its provider does not list its models".into()) };
    // Muse Code's: asked with the minted key alone, so the sign-in's own
    // token is never even read for it.
    if quota.kind == "muse" {
        return ask_muse(feed, clock, account, descriptor, &quota).await;
    }
    let credential = feed.current(account).await.map_err(|e| e.to_string())?;
    let client = feed.renewer().client().await?;
    let access = credential.secret.expose();
    match quota.kind.as_str() {
        "opencode" => Ok((ask_opencode(client, descriptor, &account.address, access, credential.account_id.as_deref(), &models_dev_url()).await?, Vec::new())),
        "claude" | "codex" => {
            let base = redeem::origin(&account.address);
            crate::signed_in::token_address_among(&base, &descriptor.hosts())?;
            let (url, headers) = if quota.kind == "claude" {
                (format!("{base}/v1/models?limit=1000"), redeem::claude_headers(access))
            } else {
                let address = account.address.trim_end_matches('/');
                (format!("{address}/models?client_version={CODEX_CLIENT_VERSION}"), redeem::codex_headers(access, credential.account_id.as_deref()))
            };
            let mut request = hyper::Request::get(&url);
            for (name, value) in &headers {
                request = request.header(*name, value.as_str());
            }
            let request = request.body(Full::new(Bytes::new())).map_err(|_| "the models cannot be asked for".to_owned())?;
            let (status, answer) = call(client, request, WITHIN).await?;
            if !(200..300).contains(&status) {
                return Err(format!("its models answered {status}"));
            }
            let answer: Value = serde_json::from_slice(&answer).map_err(|_| "its models came back with no JSON".to_owned())?;
            Ok(if quota.kind == "claude" { (from_claude(&answer), Vec::new()) } else { (from_codex(&answer), hidden_in_codex(&answer)) })
        }
        _ => {
            let Some(project) = credential.project.clone() else { return Err("no Cloud Code project yet".into()) };
            let base = account.address.as_str();
            crate::signed_in::token_address_among(base, &descriptor.hosts())?;
            let path = quota.models.clone().unwrap_or_else(|| FETCH_AVAILABLE.to_owned());
            match post(client, descriptor, base, &path, access, &project).await {
                Ok(answer) => Ok((from_cloudcode(&answer, &descriptor.models), Vec::new())),
                Err(Posted::Refused) => Err("its models were refused to this sign-in".into()),
                Err(Posted::Failed(why)) => Err(why),
            }
        }
    }
}

/// A Muse Code sign-in's minted key, and the origin it is used at: the
/// one Meta named with it (else the account's own), only ever one of the
/// provider's own hosts.
#[derive(Clone, PartialEq, Eq)]
struct MuseKey {
    key: String,
    origin: String,
}

/// Never the key itself: where it is used, alone.
impl std::fmt::Debug for MuseKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MuseKey").field("origin", &self.origin).finish_non_exhaustive()
    }
}

/// Where Meta's list is asked for with `key`: the key's origin and `path`,
/// a path alone (`/` first, never `//`, no `@`, backslash or whitespace),
/// so a descriptor's path can never send the key to another host; and the
/// whole address checked again: at the key's own authority, and one of the
/// provider's own hosts.
fn muse_models_url(key: &MuseKey, path: &str, descriptor: &Descriptor) -> Result<String, String> {
    let bad = || "its models' path is not a path at Muse Code's own host".to_owned();
    if !path.starts_with('/') || path.starts_with("//") || path.chars().any(|c| c == '@' || c == '\\' || c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let url = format!("{}{path}", key.origin);
    let uri: hyper::Uri = url.parse().map_err(|_| bad())?;
    let origin: Option<hyper::Uri> = key.origin.parse().ok();
    if uri.authority().map(|a| a.as_str().to_ascii_lowercase()) != origin.as_ref().and_then(hyper::Uri::authority).map(|a| a.as_str().to_ascii_lowercase()) {
        return Err(bad());
    }
    crate::signed_in::token_address_among(&url, &descriptor.hosts())?;
    Ok(url)
}

/// The key a Muse Code sign-in holds now, where it is usable at `now`.
/// Never the sign-in's own token: none held, it is not asked with.
fn muse_key(feed: &Feed, account: &AccountView, descriptor: &Descriptor, now: pill_proto::Millis) -> Result<MuseKey, String> {
    let Some((held, _)) = feed.held_of(account) else { return Err("it is not signed in yet".into()) };
    let Some(key) = held.usable_key(now) else { return Err("no usable key is minted for this sign-in yet".into()) };
    let origin = redeem::origin(held.api_base_url.as_deref().unwrap_or(&account.address));
    crate::signed_in::token_address_among(&origin, &descriptor.hosts())?;
    Ok(MuseKey { key: key.to_owned(), origin })
}

/// A Muse Code sign-in's models: Meta's list, asked for with the key the
/// hub minted (minted again first where it lapses soon), and Muse Code's
/// user agent. The key refused (401), it is minted again once and asked
/// again; that mint refused, the sign-in needs signing in again. A 403 is
/// the plan's or the region's word, not the key's: never minted again for
/// it, nor signed out.
async fn ask_muse(feed: &Feed, clock: &dyn Clock, account: &AccountView, descriptor: &Descriptor, quota: &crate::providers::Quota) -> Result<(Vec<FoundModel>, Vec<String>), String> {
    use pill_gateway::hub::{Accounts, CredentialError, Learned};
    // Minted again where it lapses soon, or none is held. A mint that
    // fails while the key held is still usable leaves that one to ask with.
    if let Err(err) = feed.renew_ahead(account, MUSE_KEY_AHEAD_MS).await {
        if muse_key(feed, account, descriptor, clock.now()).is_err() {
            return Err(err.to_string());
        }
    }
    let first = muse_key(feed, account, descriptor, clock.now())?;
    let client = feed.renewer().client().await?;
    let path = quota.models.as_deref().map(str::trim).filter(|p| !p.is_empty()).unwrap_or(MUSE_MODELS);
    muse_models_url(&first, path, descriptor)?;
    let get = |key: MuseKey| muse_get(client, descriptor, key, path);
    let remint = |refused: MuseKey| async move {
        let digest = pill_proto::wire::TurnGrant::token_digest_of(&refused.key);
        match feed.key_rejected(account, &digest).await {
            // Minted anew here, or by another meanwhile: the key held now.
            Ok(_) => Ok(muse_key(feed, account, descriptor, clock.now()).ok().filter(|fresh| fresh.key != refused.key)),
            // Its mint refused too: the sign-in needs signing in again.
            // Learned, the feed's own copy of the account says so at once,
            // and its row in the record follows; that row's change has the
            // grants' upkeep look at what is out at once (the runner's
            // `sweep_now` on an account's row), not at the next minute, and
            // what every node still holds on the refused key is taken back.
            // (The feed's `on_new_key` tells of a new key kept, not of this.)
            Err(CredentialError::SignIn(cause)) => {
                feed.learned(&account.name, Learned::SignIn { cause: cause.clone() }, clock.now()).await;
                Err(cause)
            }
            Err(CredentialError::Later(why)) => Err(format!("its key was refused, and a new one could not be minted now: {why}")),
        }
    };
    let answer = muse_listed(first, get, remint).await?;
    Ok((from_muse(&answer), hidden_in_muse(&answer)))
}

/// Meta's list asked for once, at the key's origin, with the key and Muse
/// Code's user agent.
async fn muse_get(client: &crate::decisions::Https, descriptor: &Descriptor, key: MuseKey, path: &str) -> Result<(u16, Bytes), String> {
    let url = muse_models_url(&key, path, descriptor)?;
    let mut request = hyper::Request::get(url).header("authorization", format!("Bearer {}", key.key)).header("accept", "application/json");
    if let Some(agent) = descriptor.user_agent() {
        request = request.header("user-agent", agent);
    }
    let request = request.body(Full::new(Bytes::new())).map_err(|_| "its models cannot be asked for".to_owned())?;
    call(client, request, WITHIN).await
}

/// Meta's list, asked for with `key`; the key refused (401), it is handed
/// to `remint` and asked for once more with the new one it gives back. None
/// back (no new key), it was refused. A 403 is no word on the key (the
/// plan's, or the region's): never minted again for, only said.
async fn muse_listed<G, GF, M, MF>(key: MuseKey, get: G, remint: M) -> Result<Value, String>
where
    G: Fn(MuseKey) -> GF,
    GF: std::future::Future<Output = Result<(u16, Bytes), String>>,
    M: FnOnce(MuseKey) -> MF,
    MF: std::future::Future<Output = Result<Option<MuseKey>, String>>,
{
    let (mut status, mut answer) = get(key.clone()).await?;
    if status == 401 {
        let Some(fresh) = remint(key).await? else { return Err(format!("its models were refused to this sign-in's key ({status})")) };
        (status, answer) = get(fresh).await?;
    }
    match status {
        200..=299 => serde_json::from_slice(&answer).map_err(|_| "its models came back with no JSON".to_owned()),
        401 => Err(format!("its models were refused even to a new key ({status})")),
        status => Err(format!("its models answered {status}")),
    }
}

/// Meta's own word on a model of its list: `metadata["muse-code"]`.
fn muse_word(entry: &Value) -> Option<&Value> {
    entry.get("metadata")?.get("muse-code").filter(|m| m.is_object())
}

/// Whether Meta hides a model of its list from Muse Code's pickers: its
/// own word (`is_hidden`, `visibility`), or the entry's.
fn muse_hidden(entry: &Value) -> bool {
    [muse_word(entry), Some(entry)]
        .into_iter()
        .flatten()
        .any(|v| v.get("is_hidden").and_then(Value::as_bool) == Some(true) || v.get("visibility").and_then(Value::as_str).is_some_and(|v| v == "hidden" || v == "hide"))
}

/// The efforts a model of Meta's list offers, as Muse Code itself reads
/// them (`zeron_harness::muse`, and the node's `harness_models::entries`):
/// `variants` first (the complete, ordered set of names), else
/// `reasoning_effort_variants` / `reasoningEffortVariants` (each a name, or
/// an object naming one by `tier`, `effort`, `value`, `id` or `name`), else
/// `supported_reasoning_levels`; known ones alone, in order. None said:
/// none here, and the model's family's ladder stands
/// ([`pill_proto::catalog::family_efforts`]).
fn muse_efforts(places: &[&Value]) -> Vec<String> {
    const LISTS: &[&str] = &["variants", "reasoning_effort_variants", "reasoningEffortVariants", "supported_reasoning_levels"];
    let listed = LISTS.iter().find_map(|k| places.iter().find_map(|v| v.get(*k).and_then(Value::as_array).filter(|a| !a.is_empty())));
    let said: Vec<&str> = listed.into_iter().flatten().filter_map(|l| l.as_str().or_else(|| ["tier", "effort", "value", "id", "name"].iter().find_map(|k| l.get(*k).and_then(Value::as_str)))).collect();
    pill_proto::api::known_efforts(said)
}

/// Meta's `/muse-code/models`: `data`, each with an `id`, and what it can
/// do in Meta's own word on it (`metadata["muse-code"]`: `name`,
/// `reasoning`, `tool_call`, `modalities.input`, `limit`), else in its own
/// fields. Hidden ones left out (they are [`hidden_in_muse`]). The model
/// one names its `background_agent_model` is the small, fast one, unless
/// it says otherwise. No two are named alike ([`named_apart`]).
pub fn from_muse(answer: &Value) -> Vec<FoundModel> {
    let list: Vec<&Value> = answer.get("data").and_then(Value::as_array).into_iter().flatten().collect();
    // A hidden model's word on its background agent is no word on the
    // models offered.
    let background: Vec<String> = list.iter().filter(|m| !muse_hidden(m)).filter_map(|m| muse_word(m).and_then(|w| text(w, &["background_agent_model"]))).collect();
    let mut found: Vec<FoundModel> = Vec::new();
    for m in list {
        let Some(id) = text(m, &["id"]) else { continue };
        if muse_hidden(m) || found.iter().any(|f| f.id == id) {
            continue;
        }
        let word = muse_word(m);
        // Meta's word first, the entry's own fields after.
        let places: Vec<&Value> = word.into_iter().chain(std::iter::once(m)).collect();
        let flag = |keys: &[&str]| places.iter().find_map(|v| keys.iter().find_map(|k| v.get(*k).and_then(Value::as_bool)));
        // A `0` says nothing: the next place's word stands.
        let limit = |keys: &[&str]| places.iter().find_map(|v| keys.iter().find_map(|k| v.pointer(k).and_then(Value::as_u64).filter(|n| *n > 0)));
        let modalities: Option<Vec<&str>> = places.iter().find_map(|v| ["/modalities/input", "/input_modalities"].iter().find_map(|k| v.pointer(k).and_then(Value::as_array))).map(|a| a.iter().filter_map(Value::as_str).collect());
        let media = pill_proto::catalog::media_said(modalities.iter().flatten().copied(), false);
        let efforts = muse_efforts(&places);
        // A name that is its id says nothing: the entry's own after it.
        let display_name = word.and_then(|w| text(w, &["name", "display_name"])).filter(|n| !n.eq_ignore_ascii_case(&id)).or_else(|| text(m, &["display_name", "displayName", "name"]).filter(|n| !n.eq_ignore_ascii_case(&id)));
        let small = places.iter().find_map(|v| small_said(v)).or_else(|| background.contains(&id).then_some(true));
        found.push(FoundModel {
            name: id.clone(),
            display_name,
            context_window: limit(&["/limit/context", "/context_window", "/context_length", "/max_input_tokens"]),
            max_output_tokens: limit(&["/limit/output", "/max_output_tokens", "/max_tokens"]),
            supports_reasoning: flag(&["reasoning", "supports_reasoning"]).or_else(|| (!efforts.is_empty()).then_some(true)),
            supports_tools: flag(&["tool_call", "supports_tools"]),
            supports_vision: flag(&["supports_vision"]).or_else(|| modalities.filter(|m| !m.is_empty()).map(|m| m.contains(&"image"))),
            supports_pdf: media.pdf,
            supports_audio: media.audio,
            supports_video: media.video,
            small_fast: small,
            efforts,
            no_efforts: false,
            id,
            speeds: Vec::new(),
        });
    }
    named_apart(&mut found);
    found
}

/// Display names that would show two models alike are cleared, so each of
/// those is shown by its own id: one that is another model's id or name
/// (Meta naming `muse-wonder-full-1.0-contributor`
/// `muse-wonder-1.0-contributor` while that model is listed too), and one
/// that two or more models share. Compared trimmed, case aside.
fn named_apart(found: &mut [FoundModel]) {
    let fold = |s: &str| s.trim().to_lowercase();
    // Each model's id, name and display name, folded once.
    let folded: Vec<(String, String, Option<String>)> = found.iter().map(|m| (fold(&m.id), fold(&m.name), m.display_name.as_deref().map(fold))).collect();
    let clashing: Vec<bool> = folded
        .iter()
        .enumerate()
        .map(|(i, (_, _, shown))| {
            let Some(shown) = shown else { return false };
            folded.iter().enumerate().filter(|(j, _)| *j != i).any(|(_, (id, name, display))| id == shown || name == shown || display.as_ref() == Some(shown))
        })
        .collect();
    for (model, clashing) in found.iter_mut().zip(clashing) {
        if clashing {
            model.display_name = None;
        }
    }
}

/// The ids Meta's list hides from Muse Code's pickers
/// (`metadata["muse-code"].is_hidden`, or `visibility: "hidden"`): never
/// offered ([`pill_proto::catalog::Discovery::hidden`]).
pub fn hidden_in_muse(answer: &Value) -> Vec<String> {
    let mut hidden: Vec<String> = Vec::new();
    for id in answer.get("data").and_then(Value::as_array).into_iter().flatten().filter(|m| muse_hidden(m)).filter_map(|m| text(m, &["id"])) {
        if !hidden.contains(&id) {
            hidden.push(id);
        }
    }
    hidden
}

fn text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Whether a listed model's own metadata says it is the small, fast one:
/// a flag, or a role or tier that says so. None: it says nothing.
fn small_said(v: &Value) -> Option<bool> {
    if let Some(flag) = ["is_small_fast", "isSmallFast", "small_fast", "small"].iter().find_map(|k| v.get(*k).and_then(Value::as_bool)) {
        return Some(flag);
    }
    let said = ["role", "modelRole", "model_role", "tier", "size", "class"].iter().find_map(|k| v.get(*k).and_then(Value::as_str))?.to_ascii_lowercase();
    if ["small", "fast", "lite", "light", "background", "cheap", "mini"].iter().any(|w| said.contains(w)) {
        Some(true)
    } else if ["large", "standard", "default", "pro", "max", "frontier"].iter().any(|w| said.contains(w)) {
        Some(false)
    } else {
        None
    }
}

fn number(v: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| v.get(*k).and_then(Value::as_u64)).filter(|n| *n > 0)
}

/// Claude's `/v1/models`: `data`, each with an `id` and `display_name`,
/// its limits (`max_input_tokens`, `max_tokens`) and, where Claude says
/// them, its `capabilities` (image and PDF input, thinking, effort levels).
pub fn from_claude(answer: &Value) -> Vec<FoundModel> {
    let mut found: Vec<FoundModel> = Vec::new();
    for m in answer.get("data").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = text(m, &["id"]) else { continue };
        let window = number(m, &["max_input_tokens", "context_window"]);
        // A dated snapshot (`claude-sonnet-4-5-20250929`) is the model by
        // its undated name, asked for by its dated id. One name is one
        // model: the undated id where Claude lists it, else the newest
        // snapshot.
        let (name, date) = match undated(&id) {
            Some((name, date)) => (name.to_owned(), Some(date.to_owned())),
            None => (id.clone(), None),
        };
        let most = number(m, &["max_tokens", "max_output_tokens"]);
        let speeds = claude_speeds(m, &name);
        let efforts = pill_proto::api::claude_efforts(m);
        let model = FoundModel {
            name,
            id,
            display_name: text(m, &["display_name"]),
            context_window: window,
            max_output_tokens: most,
            supports_reasoning: pill_proto::api::claude_capability(m, "thinking"),
            supports_vision: pill_proto::api::claude_capability(m, "image_input"),
            supports_pdf: pill_proto::api::claude_capability(m, "pdf_input"),
            small_fast: small_said(m),
            no_efforts: efforts.as_ref().is_some_and(Vec::is_empty),
            efforts: efforts.unwrap_or_default(),
            speeds,
            ..FoundModel::default()
        };
        match found.iter_mut().find(|f| f.name == model.name) {
            None => found.push(model),
            Some(there) => {
                let there_date = undated(&there.id).map(|(_, d)| d.to_owned());
                let newer = match (&there_date, &date) {
                    // The undated id stands.
                    (None, _) => false,
                    (Some(_), None) => true,
                    (Some(a), Some(b)) => b > a,
                };
                if newer {
                    *there = model;
                }
            }
        }
    }
    found
}

/// The speeds a model of Claude's `/v1/models` offers: `standard` and
/// `fast` where it says it supports fast mode (`supports_fast_mode` /
/// `supportsFastMode`), `standard` alone where it says it does not; where
/// it says nothing, its family's by its undated name
/// ([`pill_proto::catalog::family_speeds`]).
fn claude_speeds(m: &Value, name: &str) -> Vec<String> {
    match ["supports_fast_mode", "supportsFastMode"].iter().find_map(|k| m.get(*k).and_then(Value::as_bool)) {
        Some(true) => pill_proto::api::known_speeds(["standard", "fast"]),
        Some(false) => pill_proto::api::known_speeds(["standard"]),
        None => pill_proto::catalog::family_speeds(name),
    }
}

/// The speeds (service tiers) a model of Codex's `/models` offers: its
/// `service_tiers` (objects with an `id`, or bare names) and its
/// `additional_speed_tiers`, canonical (`priority` is `fast`, `default`
/// is `standard`) and in order, `standard` always among them. None where
/// it says neither: not known (an older listing), not `standard` alone.
fn codex_speeds(m: &Value) -> Vec<String> {
    let keys = ["service_tiers", "serviceTiers", "additional_speed_tiers", "additionalSpeedTiers"];
    let lists: Vec<&Vec<Value>> = keys.iter().filter_map(|k| m.get(*k).and_then(Value::as_array)).collect();
    if lists.is_empty() {
        return Vec::new();
    }
    let said = lists.into_iter().flatten().filter_map(|t| t.get("id").and_then(Value::as_str).or_else(|| t.as_str()));
    pill_proto::api::known_speeds(std::iter::once(pill_proto::catalog::STANDARD_SPEED).chain(said))
}

/// A Claude id that ends in a snapshot's date (`-YYYYMMDD`): its name
/// without it, and the date.
fn undated(id: &str) -> Option<(&str, &str)> {
    let (name, date) = id.rsplit_once('-')?;
    let ok = date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) && date.starts_with("20") && !name.is_empty();
    let (month, day) = (date.get(4..6)?.parse::<u8>().ok()?, date.get(6..8)?.parse::<u8>().ok()?);
    (ok && (1..=12).contains(&month) && (1..=31).contains(&day)).then_some((name, date))
}

/// Whether a model of Codex's `/models` is hidden from its pickers.
fn codex_hidden(m: &Value) -> bool {
    pill_proto::api::codex_model_hidden(m)
}

/// Codex's `/models`: `models`, each with a `slug`; hidden ones left out
/// (they are [`hidden_in_codex`]).
pub fn from_codex(answer: &Value) -> Vec<FoundModel> {
    let list = answer.get("models").or_else(|| answer.get("data")).and_then(Value::as_array);
    let mut found = Vec::new();
    for m in list.into_iter().flatten() {
        let Some(id) = text(m, &["slug", "id", "model"]) else { continue };
        if codex_hidden(m) {
            continue;
        }
        let modalities: Vec<&str> = m.get("input_modalities").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let media = pill_proto::catalog::media_said(modalities.iter().copied(), false);
        let levels = m.get("supported_reasoning_levels").and_then(Value::as_array);
        let reasoning = levels.map(|a| !a.is_empty());
        // Each level an object (`{"effort": "persistent", "description":
        // ..}`, as `/models` says it) or a bare name.
        let said: Vec<&str> = levels.into_iter().flatten().filter_map(|l| l.get("effort").and_then(Value::as_str).or_else(|| l.as_str())).collect();
        found.push(FoundModel {
            name: id.clone(),
            id,
            display_name: text(m, &["display_name", "displayName", "name"]),
            context_window: number(m, &["context_window", "max_context_window"]),
            max_output_tokens: number(m, &["max_output_tokens", "max_tokens", "max_completion_tokens"]),
            supports_reasoning: reasoning,
            supports_vision: (!modalities.is_empty()).then(|| modalities.contains(&"image")),
            supports_pdf: media.pdf,
            supports_audio: media.audio,
            supports_video: media.video,
            supports_tools: None,
            small_fast: small_said(m),
            efforts: pill_proto::api::known_efforts(said),
            no_efforts: false,
            speeds: codex_speeds(m),
        });
    }
    found
}

/// The slugs Codex's `/models` lists as hidden from its pickers: never
/// offered, but the plan serves them ([`pill_proto::catalog::Discovery::hidden`]).
pub fn hidden_in_codex(answer: &Value) -> Vec<String> {
    let list = answer.get("models").or_else(|| answer.get("data")).and_then(Value::as_array);
    list.into_iter().flatten().filter(|m| codex_hidden(m)).filter_map(|m| text(m, &["slug", "id", "model"])).collect()
}

/// The names Pill gives a model Cloud Code lists as `id`: each name the
/// descriptor maps to it (with an effort, `gemini-4-neon-high(high)`, or
/// tiered), or the id itself.
pub(super) fn names_of(id: &str, known: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let base = |there: &str| there.split('(').next().unwrap_or(there).trim().to_owned();
    let mut names: Vec<(String, String)> = known.iter().filter(|(name, there)| name.as_str() == id || there.as_str() == id || base(there) == id).map(|(n, t)| (n.clone(), t.clone())).collect();
    if names.is_empty() {
        names.push((id.to_owned(), id.to_owned()));
    }
    names
}

/// A model's name for people without the effort of the slug it was said of:
/// `Gemini 4 Neon (High)` is `Gemini 4 Neon`.
fn without_effort(display: &str) -> String {
    let display = display.trim();
    let is_effort = |word: &str| pill_proto::catalog::effort_rank(word).is_some();
    let cut = match display.strip_suffix(')').and_then(|d| d.rsplit_once('(')) {
        Some((name, effort)) if is_effort(effort) => name.trim_end(),
        _ => display.rsplit_once(' ').filter(|(_, effort)| is_effort(effort)).map_or(display, |(name, _)| name.trim_end()),
    };
    if cut.is_empty() { display.to_owned() } else { cut.to_owned() }
}

/// Cloud Code's `fetchAvailableModels`: `models`, a map of ids (or a
/// list), each with a `displayName`. Antigravity's own agent models alone, by
/// base name with the efforts it lists of each
/// ([`crate::antigravity_base_models`]): internal ones, other makers' and
/// those that draw are left out. What it says of a model is taken from its
/// base name's entry, else from its slugs', the highest effort's first.
pub fn from_cloudcode(answer: &Value, known: &BTreeMap<String, String>) -> Vec<FoundModel> {
    let mut listed: Vec<(String, Value)> = Vec::new();
    match answer.get("models") {
        Some(Value::Object(map)) => listed.extend(map.iter().map(|(id, info)| (id.clone(), info.clone()))),
        Some(Value::Array(list)) => listed.extend(list.iter().filter_map(|m| text(m, &["id", "model", "name"]).map(|id| (id, m.clone())))),
        _ => {}
    }
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    // Each base name's entries, by how much each has to say of it.
    let mut said: BTreeMap<String, Vec<(usize, Value)>> = BTreeMap::new();
    for (id, info) in listed {
        let id = id.trim_start_matches("ag/").trim_start_matches("antigravity/").trim_start_matches("models/").to_owned();
        if id.is_empty() || info.get("isInternal").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        for (name, there) in names_of(&id, known) {
            if let Some((base, effort)) = crate::antigravity_base(&name) {
                said.entry(base).or_default().push((effort.unwrap_or(usize::MAX), info.clone()));
            }
            names.insert(name, there);
        }
    }
    let (models, mut efforts) = crate::antigravity_base_models(&names);
    models
        .into_iter()
        .map(|(name, id)| {
            let mut infos = said.remove(&name).unwrap_or_default();
            infos.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
            let infos: Vec<Value> = infos.into_iter().map(|(_, info)| info).collect();
            let word = |keys: &[&str]| infos.iter().find_map(|info| text(info, keys));
            let count = |keys: &[&str]| infos.iter().find_map(|info| number(info, keys));
            let flag = |key: &str| infos.iter().find_map(|info| info.get(key).and_then(Value::as_bool));
            FoundModel {
                display_name: word(&["displayName", "display_name"]).map(|display| without_effort(&display)),
                context_window: count(&["maxTokens", "inputTokenLimit", "contextWindow"]),
                max_output_tokens: count(&["outputTokenLimit", "maxOutputTokens"]),
                supports_reasoning: flag("supportsThinking"),
                supports_vision: flag("supportsImages"),
                supports_tools: None,
                small_fast: infos.iter().find_map(small_said),
                efforts: efforts.remove(&name).unwrap_or_default(),
                name,
                id,
                // Cloud Code says nothing of PDFs, audio or video: none
                // (deny by default).
                ..FoundModel::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claudes_list_is_read_with_names_and_windows() {
        let found = from_claude(&json!({ "data": [
            { "type": "model", "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5", "max_input_tokens": 1000000, "max_tokens": 128000 },
            { "type": "model", "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5" },
            { "type": "model" }
        ], "has_more": false }));
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["claude-opus-5-5", "claude-haiku-5-5"]);
        assert_eq!((found[0].display_name.as_deref(), found[0].context_window, found[0].max_output_tokens), (Some("Claude Opus 5.5"), Some(1_000_000), Some(128_000)));
        assert_eq!(found[1].max_output_tokens, None);
        let found = from_claude(&json!({ "data": [ { "id": "claude-x", "max_output_tokens": 64000 } ] }));
        assert_eq!(found[0].max_output_tokens, Some(64_000));
    }

    /// Claude 5.6's `/v1/models` entry, capabilities and all: its window,
    /// output cap, image and PDF input, thinking and five effort levels.
    #[test]
    fn claudes_capabilities_are_read_where_said() {
        let full = json!({ "data": [ {
            "type": "model", "id": "claude-opus-5-6", "display_name": "Claude Opus 5.6",
            "max_input_tokens": 1000000, "max_tokens": 128000,
            "capabilities": {
                "batch": { "supported": true },
                "image_input": { "supported": true },
                "pdf_input": { "supported": true },
                "structured_outputs": { "supported": true },
                "thinking": { "supported": true, "types": { "enabled": { "supported": false }, "adaptive": { "supported": true } } },
                "effort": { "supported": true, "max": { "supported": true }, "low": { "supported": true }, "medium": { "supported": true }, "high": { "supported": true }, "xhigh": { "supported": true } }
            }
        } ] });
        let opus = &from_claude(&full)[0];
        assert_eq!((opus.name.as_str(), opus.display_name.as_deref()), ("claude-opus-5-6", Some("Claude Opus 5.6")));
        assert_eq!((opus.context_window, opus.max_output_tokens), (Some(1_000_000), Some(128_000)));
        assert_eq!((opus.supports_vision, opus.supports_pdf, opus.supports_reasoning), (Some(true), Some(true), Some(true)));
        assert_eq!(opus.efforts, ["low", "medium", "high", "xhigh", "max"], "known levels, in order");

        // Flags said false stay false; levels not supported (or unknown) are left out.
        let partial = json!({ "data": [ {
            "id": "claude-partial",
            "capabilities": {
                "image_input": { "supported": false },
                "pdf_input": {},
                "thinking": { "supported": false },
                "effort": { "supported": true, "low": { "supported": true }, "high": { "supported": false }, "max": { "supported": true }, "ultra": { "supported": true } }
            }
        } ] });
        let partial = &from_claude(&partial)[0];
        assert_eq!((partial.supports_vision, partial.supports_pdf, partial.supports_reasoning), (Some(false), None, Some(false)));
        assert_eq!((partial.efforts.as_slice(), partial.no_efforts), (["low", "max"].map(str::to_owned).as_slice(), false));

        // Effort not supported: said to take none, whatever its leaves say.
        // Unsaid: no levels, and not said to take none.
        for (effort, none) in [
            (json!({ "supported": false }), true),
            (json!({ "supported": false, "low": { "supported": true } }), true),
            (json!({ "low": { "supported": true } }), false),
            (json!({}), false),
        ] {
            let found = from_claude(&json!({ "data": [ { "id": "claude-x", "capabilities": { "effort": effort } } ] }));
            assert_eq!((found[0].efforts.is_empty(), found[0].no_efforts), (true, none), "{effort}");
        }

        // No `capabilities` (an older API version): nothing said, as before.
        let bare = &from_claude(&json!({ "data": [ { "id": "claude-sonnet-5-6", "max_input_tokens": 1000000, "max_tokens": 128000 } ] }))[0];
        assert_eq!((bare.supports_vision, bare.supports_pdf, bare.supports_reasoning), (None, None, None));
        assert!(bare.efforts.is_empty() && !bare.no_efforts);
        assert_eq!((bare.context_window, bare.max_output_tokens), (Some(1_000_000), Some(128_000)));
    }

    #[test]
    fn a_dated_claude_snapshot_is_found_by_its_undated_name() {
        let found = from_claude(&json!({ "data": [
            { "type": "model", "id": "claude-sonnet-4-5-20250929", "display_name": "Claude Sonnet 4.5" },
            { "type": "model", "id": "claude-haiku-4-5-20251001" },
            { "type": "model", "id": "claude-haiku-4-5-20250101" },
            { "type": "model", "id": "claude-opus-4-1-20250805" },
            { "type": "model", "id": "claude-opus-4-1" },
            { "type": "model", "id": "claude-opus-5-5" },
            { "type": "model", "id": "claude-test-99999999" }
        ] }));
        let named: Vec<(&str, &str)> = found.iter().map(|f| (f.name.as_str(), f.id.as_str())).collect();
        assert_eq!(
            named,
            [
                ("claude-sonnet-4-5", "claude-sonnet-4-5-20250929"),
                // The newest snapshot of two.
                ("claude-haiku-4-5", "claude-haiku-4-5-20251001"),
                // The undated id, listed beside a snapshot, stands.
                ("claude-opus-4-1", "claude-opus-4-1"),
                ("claude-opus-5-5", "claude-opus-5-5"),
                // Not a date.
                ("claude-test-99999999", "claude-test-99999999"),
            ]
        );
        assert_eq!(found[0].display_name.as_deref(), Some("Claude Sonnet 4.5"));
        // The undated name already there is kept, whatever the order.
        let found = from_claude(&json!({ "data": [ { "id": "claude-sonnet-4-5" }, { "id": "claude-sonnet-4-5-20250929" } ] }));
        assert_eq!(found.iter().map(|f| (f.name.as_str(), f.id.as_str())).collect::<Vec<_>>(), [("claude-sonnet-4-5", "claude-sonnet-4-5")]);
    }

    #[test]
    fn codexs_list_leaves_out_hidden_models_and_reads_what_each_takes() {
        let found = from_codex(&json!({ "models": [
            { "slug": "gpt-6-codex", "display_name": "GPT-6 Codex", "context_window": 400000, "max_output_tokens": 128000, "supported_reasoning_levels": [{"effort": "high"}], "input_modalities": ["text", "image"], "visibility": "list" },
            { "slug": "gpt-6-codex-mini", "supported_reasoning_levels": [], "input_modalities": ["text"], "role": "small" },
            { "slug": "internal-thing", "visibility": "hide" }
        ] }));
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|f| f.name != "internal-thing"), "never offered");
        let answer = json!({ "models": [
            { "slug": "gpt-6-codex", "visibility": "list" },
            { "slug": "gpt-6.1-terra", "visibility": "hide" },
            { "slug": "codex-auto-review", "visibility": "hidden" },
            { "slug": "plain" }
        ] });
        assert_eq!(hidden_in_codex(&answer), ["gpt-6.1-terra", "codex-auto-review"], "served by the plan, though hidden");
        assert_eq!(from_codex(&answer).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["gpt-6-codex", "plain"]);
        assert!(hidden_in_codex(&json!({ "nothing": [] })).is_empty());
        assert_eq!((found[0].supports_reasoning, found[0].supports_vision, found[0].context_window), (Some(true), Some(true), Some(400_000)));
        assert_eq!((found[1].supports_reasoning, found[1].supports_vision, found[1].small_fast), (Some(false), Some(false), Some(true)));
        assert_eq!(found[0].small_fast, None, "nothing said");
        assert_eq!((found[0].max_output_tokens, found[1].max_output_tokens), (Some(128_000), None));
        let found = from_codex(&json!({ "models": [ { "slug": "a", "max_tokens": 9000 }, { "slug": "b", "max_completion_tokens": 7000 } ] }));
        assert_eq!((found[0].max_output_tokens, found[1].max_output_tokens), (Some(9_000), Some(7_000)));
    }

    /// Codex's `supported_reasoning_levels` are kept as the model's
    /// efforts, objects or bare names, known ones alone and in order:
    /// `ultra` and `persistent` too.
    #[test]
    fn codexs_reasoning_levels_are_the_models_efforts() {
        let found = from_codex(&json!({ "models": [
            { "slug": "gpt-6.3-astra", "supported_reasoning_levels": [
                {"effort": "low", "description": "Fast"}, {"effort": "medium"}, {"effort": "high"}, {"effort": "xhigh"},
                {"effort": "max"}, {"effort": "ultra"}, {"effort": "persistent", "description": "Keeps going"}
            ] },
            { "slug": "gpt-6.1-terra", "supported_reasoning_levels": ["persistent", "low", "turbo", "high"] },
            { "slug": "gpt-6-codex-mini", "supported_reasoning_levels": [] },
            { "slug": "plain" }
        ] }));
        let by = |id: &str| found.iter().find(|f| f.name == id).unwrap();
        assert_eq!(by("gpt-6.3-astra").efforts, ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"]);
        assert_eq!(by("gpt-6.3-astra").supports_reasoning, Some(true));
        assert_eq!(by("gpt-6.1-terra").efforts, ["low", "high", "persistent"]);
        assert!(by("gpt-6-codex-mini").efforts.is_empty());
        assert_eq!(by("gpt-6-codex-mini").supports_reasoning, Some(false));
        assert!(by("plain").efforts.is_empty());
        assert_eq!(by("plain").supports_reasoning, None);
        assert_eq!(super::CODEX_CLIENT_VERSION, "0.180.0");
    }

    /// Codex's service tiers are the model's speeds: objects or bare
    /// names, `priority` read as `fast`, `standard` always among them; a
    /// model listing none says nothing (not `standard` alone), and an
    /// empty list is `standard` alone.
    #[test]
    fn codexs_service_tiers_are_the_models_speeds() {
        let found = from_codex(&json!({ "models": [
            { "slug": "gpt-6.3-astra", "service_tiers": [{"id": "priority", "name": "Fast"}], "additional_speed_tiers": ["ultrafast"] },
            { "slug": "gpt-6-sol", "service_tiers": ["fast", "turbo"] },
            { "slug": "gpt-6-luna", "service_tiers": [] },
            { "slug": "gpt-6-flex", "serviceTiers": [{"id": "flex"}, {"id": "default"}] },
            { "slug": "plain" }
        ] }));
        let by = |id: &str| found.iter().find(|f| f.name == id).unwrap();
        assert_eq!(by("gpt-6.3-astra").speeds, ["standard", "fast", "ultrafast"]);
        assert_eq!(by("gpt-6-sol").speeds, ["standard", "fast"]);
        assert_eq!(by("gpt-6-luna").speeds, ["standard"]);
        assert_eq!(by("gpt-6-flex").speeds, ["flex", "standard"]);
        assert!(by("plain").speeds.is_empty());
    }

    /// Claude's fast mode as its list says it, else its family's by its
    /// undated name; never for a model that is not one of fast mode's.
    #[test]
    fn claudes_fast_mode_is_the_models_speeds() {
        let found = from_claude(&json!({ "data": [
            { "id": "claude-opus-5-5-20261101", "display_name": "Opus 5.5" },
            { "id": "claude-sonnet-5-5", "supports_fast_mode": true },
            { "id": "claude-fable-5-2", "supportsFastMode": false },
            { "id": "claude-haiku-4-5" }
        ] }));
        let by = |id: &str| found.iter().find(|f| f.name == id).unwrap();
        assert_eq!(by("claude-opus-5-5").speeds, ["standard", "fast"], "its family's, by its undated name");
        assert_eq!(by("claude-sonnet-5-5").speeds, ["standard", "fast"], "as said");
        assert_eq!(by("claude-fable-5-2").speeds, ["standard"], "said not: standard alone");
        assert!(by("claude-haiku-4-5").speeds.is_empty());
    }

    /// The Codex client version `/models` is asked with is the one Codex is
    /// pinned at (`packaging/harness-pins.json`): the two never drift.
    #[test]
    fn the_codex_client_version_is_codexs_pin() {
        let pins: Value = serde_json::from_str(crate::sandbox_warm::HARNESS_PINS_JSON).unwrap();
        let pinned = pins.pointer("/harnesses/codex/install/pinned/0/version").and_then(Value::as_str);
        assert_eq!(pinned, Some(super::CODEX_CLIENT_VERSION), "bump CODEX_CLIENT_VERSION with Codex's pin");
    }

    #[test]
    fn cloud_codes_list_goes_by_base_name_with_its_efforts() {
        let known = BTreeMap::from([
            ("gemini-4-neon-high".to_owned(), "gemini-4-neon-high(high)".to_owned()),
            ("gemini-3.7-flash-high".to_owned(), "gemini-3.7-flash-tiered(high)".to_owned()),
            ("gemini-3.7-flash-low".to_owned(), "gemini-3.7-flash-tiered(low)".to_owned()),
        ]);
        let found = from_cloudcode(
            &json!({ "models": {
                "gemini-4-neon-high": { "displayName": "Gemini 4 Neon (High)", "maxTokens": 1048576, "outputTokenLimit": 65536, "supportsImages": true, "supportsThinking": true },
                "gemini-4-neon-low": { "displayName": "Gemini 4 Neon (Low)" },
                "gemini-3.7-flash-tiered": { "displayName": "Gemini 3.7 Flash", "maxOutputTokens": 32768 },
                "gemini-9-new": { "displayName": "Gemini 9" },
                "gemini-2.5-flash": {},
                "chat_internal": { "isInternal": true },
                "gemini-5-xenon-high": { "isInternal": true }
            } }),
            &known,
        );
        let names: Vec<(&str, &str)> = found.iter().map(|f| (f.name.as_str(), f.id.as_str())).collect();
        assert_eq!(names, [("gemini-2.5-flash", ""), ("gemini-3.7-flash", ""), ("gemini-4-neon", ""), ("gemini-9-new", "")]);
        let by = |name: &str| found.iter().find(|f| f.name == name).unwrap();
        let neon = by("gemini-4-neon");
        assert_eq!(neon.efforts, ["low", "high"], "those it lists, in order");
        assert_eq!(neon.display_name.as_deref(), Some("Gemini 4 Neon"), "never one effort's name");
        assert_eq!((neon.supports_vision, neon.supports_reasoning, neon.context_window, neon.max_output_tokens), (Some(true), Some(true), Some(1_048_576), Some(65_536)));
        assert_eq!((by("gemini-3.7-flash").max_output_tokens, by("gemini-3.7-flash").efforts.as_slice()), (Some(32_768), ["low", "high"].map(str::to_owned).as_slice()));
        assert_eq!((by("gemini-9-new").max_output_tokens, by("gemini-9-new").efforts.len()), (None, 0));
        assert!(by("gemini-2.5-flash").efforts.is_empty() && !by("gemini-2.5-flash").no_efforts);
    }

    /// Everything a live account may list, by the shipped descriptor: only
    /// Antigravity's own agent models, and each names the slug of the effort
    /// a turn asks.
    #[test]
    fn a_live_listing_offers_antigravitys_own_models_alone() {
        let descriptor: Value = serde_json::from_str(include_str!("../../../../providers/google-antigravity.json")).unwrap();
        let known: BTreeMap<String, String> = serde_json::from_value(descriptor["models"].clone()).unwrap();
        let mut models: serde_json::Map<String, Value> = known.values().map(|there| (there.split('(').next().unwrap().to_owned(), json!({}))).collect();
        for other in ["tab_flash_lite_preview", "gemini-3-pro-image", "gemini-nano-banana-3", "imagen-4", "claude-opus-5-6", "gpt-oss-120b", "mystery-model"] {
            models.insert(other.into(), json!({ "recommended": false }));
        }
        let found = from_cloudcode(&json!({ "models": models }), &known);
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, crate::antigravity_base_models(&known).0.keys().map(String::as_str).collect::<Vec<_>>(), "as the descriptor's own");
        for model in &found {
            assert!(model.id.is_empty() && !model.efforts.is_empty(), "{model:?}");
            for effort in &model.efforts {
                assert_eq!(crate::harness_route::antigravity_slug_checked(&model.name, Some(effort), &model.efforts), Ok(format!("{}-{effort}", model.name)));
            }
        }
        assert_eq!(found.iter().find(|f| f.name == "gemini-3.1-pro").unwrap().efforts, ["low", "high"], "its high runs as `gemini-pro-agent`");
    }

    /// Helium as live Antigravity accounts list it (`gemini-helium` and an
    /// id per effort) is one model, at each effort.
    #[test]
    fn helium_is_one_model_at_every_effort_listed() {
        let descriptor: Value = serde_json::from_str(include_str!("../../../../providers/google-antigravity.json")).unwrap();
        let known: BTreeMap<String, String> = serde_json::from_value(descriptor["models"].clone()).unwrap();
        let found = from_cloudcode(
            &json!({ "models": {
                "gemini-helium": { "displayName": "Gemini Helium" },
                "gemini-helium-low": {}, "gemini-helium-medium": {}, "gemini-helium-high": {}, "gemini-helium-xhigh": {}
            } }),
            &known,
        );
        let [helium] = found.as_slice() else { panic!("{found:?}") };
        assert_eq!((helium.name.as_str(), helium.id.as_str(), helium.display_name.as_deref()), ("gemini-helium", "", Some("Gemini Helium")));
        assert_eq!(helium.efforts, ["low", "medium", "high", "xhigh"]);
    }

    // ------------------------------------------- asked of a stand-in

    use crate::clock::ManualClock;
    use crate::keys::Keys;
    use crate::signed_in::Held;
    use pill_proto::{AccountKind, AccountState};
    use std::sync::Arc;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-discover-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn view(name: &str, provider: &str, format: &str, address: &str) -> AccountView {
        AccountView {
            name: name.into(),
            provider: provider.into(),
            kind: AccountKind::SignIn,
            format: format.into(),
            address: address.into(),
            credential: format!("account:{name}"),
            key_in: None,
            models: BTreeMap::new(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: false,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: false,
            model_caps: Default::default(),
        }
    }

    /// Each subscription is asked at its own address, with its own
    /// client's headers and the sign-in's token; what it lists is read.
    #[tokio::test]
    async fn each_subscription_is_asked_for_its_models_with_its_own_token_and_headers() {
        let dir = scratch("ask");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let (base, seen) = crate::cloudcode::tests::fake(|seen| {
            if seen.path.starts_with("/v1/models") {
                (200, json!({ "data": [{ "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5" }, { "id": "claude-opus-5-5" }] }).to_string())
            } else if seen.path.starts_with("/backend-api/codex/models") {
                (200, json!({ "models": [{ "slug": "gpt-6-codex", "input_modalities": ["text", "image"] }, { "slug": "gpt-6-codex-mini" }] }).to_string())
            } else if seen.path.ends_with(":fetchAvailableModels") {
                (200, json!({ "models": { "gemini-3.8-flash": { "displayName": "Gemini 3.8 Flash" } } }).to_string())
            } else {
                (404, "{}".into())
            }
        })
        .await;
        let claude = view("cl", "claude", "messages", &base);
        let codex = view("cx", "codex", "responses", &format!("{base}/backend-api/codex"));
        let ag = view("ag", "google-antigravity", "gemini", &base);
        keys.put_secret(&claude.credential, &Held::from_secret("claude-token").to_secret(), 1).unwrap();
        let mut held = Held::from_secret("codex-token");
        held.account_id = Some("ws-1".into());
        keys.put_secret(&codex.credential, &held.to_secret(), 1).unwrap();
        let mut held = Held::from_secret("ag-token");
        held.project = Some("proj-1".into());
        keys.put_secret(&ag.credential, &held.to_secret(), 1).unwrap();
        let clock = ManualClock::at(1_900_000_000_000);
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(1_900_000_000_000)), vec![claude.clone(), codex.clone(), ag.clone()]);
        let providers = crate::providers::registry();

        let (found, _) = ask(&feed, &clock, &claude, &providers.find("claude").unwrap()).await.unwrap();
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["claude-haiku-5-5", "claude-opus-5-5"]);
        let (found, _) = ask(&feed, &clock, &codex, &providers.find("codex").unwrap()).await.unwrap();
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["gpt-6-codex", "gpt-6-codex-mini"]);
        let (found, _) = ask(&feed, &clock, &ag, &providers.find("google-antigravity").unwrap()).await.unwrap();
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["gemini-3.8-flash"]);

        {
            let seen = seen.lock().unwrap();
            let claude_ask = seen.iter().find(|s| s.path.starts_with("/v1/models")).unwrap();
            assert_eq!((claude_ask.header("authorization"), claude_ask.header("anthropic-beta")), (Some("Bearer claude-token"), Some("oauth-2025-04-20")));
            let codex_ask = seen.iter().find(|s| s.path.starts_with("/backend-api/codex/models")).unwrap();
            assert!(codex_ask.path.contains("client_version="), "{}", codex_ask.path);
            assert_eq!((codex_ask.header("authorization"), codex_ask.header("chatgpt-account-id")), (Some("Bearer codex-token"), Some("ws-1")));
            let ag_ask = seen.iter().find(|s| s.path.ends_with(":fetchAvailableModels")).unwrap();
            assert_eq!(ag_ask.header("authorization"), Some("Bearer ag-token"));
            assert!(ag_ask.body.contains("proj-1"));
        }

        // An address that is not the provider's is never sent the token.
        let elsewhere = view("cl2", "claude", "messages", "https://models.example");
        keys.put_secret(&elsewhere.credential, &Held::from_secret("other-token").to_secret(), 1).unwrap();
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(1_900_000_000_000)), vec![elsewhere.clone()]);
        assert!(ask(&feed, &clock, &elsewhere, &providers.find("claude").unwrap()).await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------- Muse Code

    /// Meta's `/muse-code/models`, as it answers: what each can do in its
    /// own metadata, hidden ones apart.
    fn muse_list() -> Value {
        json!({ "object": "list", "data": [
            { "id": "muse-wonder-1.0", "object": "model", "owned_by": "meta", "metadata": { "muse-code": {
                "name": "Muse Wonder 1.0", "is_hidden": false, "reasoning": true, "tool_call": true,
                "modalities": { "input": ["text", "image"], "output": ["text"] }, "limit": { "context": 1007997, "output": 128000 },
                "reasoning_effort_variants": ["low", "medium", "high", "turbo"], "background_agent_model": "muse-spark-1.3" } } },
            { "id": "muse-spark-1.3", "metadata": { "muse-code": { "name": "muse-spark-1.3", "is_hidden": false, "reasoning": false, "tool_call": true,
                "modalities": { "input": ["text"] }, "limit": { "context": 200000, "output": 32000 } } } },
            { "id": "muse-ember-1.1", "supported_reasoning_levels": [{ "effort": "low" }, { "effort": "xhigh" }], "metadata": { "muse-code": { "name": "Muse Ember 1.1", "small_fast": false } } },
            { "id": "assetgen-image-2", "metadata": { "muse-code": { "name": "AssetGen", "is_hidden": true } } },
            { "id": "muse-wonder-1.0-contributor", "metadata": { "muse-code": { "is_hidden": true, "limit": { "context": 1, "output": 1 } } } },
            { "id": "muse-preview", "visibility": "hidden" },
            { "id": "no-metadata" },
            { "metadata": { "muse-code": { "name": "No id" } } }
        ] })
    }

    #[test]
    fn metas_muse_list_is_read_from_its_own_metadata_and_hidden_models_are_kept_apart() {
        let found = from_muse(&muse_list());
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["muse-wonder-1.0", "muse-spark-1.3", "muse-ember-1.1", "no-metadata"]);
        let wonder = &found[0];
        assert_eq!(
            (wonder.id.as_str(), wonder.display_name.as_deref(), wonder.context_window, wonder.max_output_tokens, wonder.supports_reasoning, wonder.supports_tools, wonder.supports_vision, wonder.small_fast),
            ("muse-wonder-1.0", Some("Muse Wonder 1.0"), Some(1_007_997), Some(128_000), Some(true), Some(true), Some(true), None)
        );
        assert_eq!(wonder.efforts, ["low", "medium", "high"], "known efforts alone, in order");
        let spark = &found[1];
        assert_eq!(
            (spark.display_name.as_deref(), spark.context_window, spark.max_output_tokens, spark.supports_reasoning, spark.supports_vision, spark.small_fast),
            (None, Some(200_000), Some(32_000), Some(false), Some(false), Some(true)),
            "a name that is its id says nothing more; the background agent's model is the small, fast one"
        );
        let ember = &found[2];
        assert_eq!((ember.display_name.as_deref(), ember.efforts.as_slice(), ember.supports_reasoning, ember.small_fast), (Some("Muse Ember 1.1"), &["low".to_owned(), "xhigh".to_owned()][..], Some(true), Some(false)));
        assert_eq!(found[3], FoundModel { name: "no-metadata".into(), id: "no-metadata".into(), ..FoundModel::default() });
        assert_eq!(hidden_in_muse(&muse_list()), ["assetgen-image-2", "muse-wonder-1.0-contributor", "muse-preview"]);
        // An empty list, or none: nothing found, nothing hidden.
        for empty in [json!({ "data": [] }), json!({}), json!({ "data": "no" })] {
            assert!(from_muse(&empty).is_empty() && hidden_in_muse(&empty).is_empty(), "{empty}");
        }
    }

    /// Efforts as Muse Code reads them: `variants` first (ordered names),
    /// else `reasoning_effort_variants` / `reasoningEffortVariants` (names,
    /// or objects naming one by `tier`), else `supported_reasoning_levels`.
    /// A name that is the id falls back to the entry's; a `0` limit to the
    /// entry's; `is_hidden` on the entry hides it; a hidden model's
    /// background agent says nothing.
    #[test]
    fn metas_muse_list_reads_efforts_names_limits_and_hidden_as_muse_code_does() {
        let found = from_muse(&json!({ "data": [
            { "id": "muse-wonder-1.1", "metadata": { "muse-code": {
                "variants": ["low", "medium", "high", "xhigh", "max"],
                "reasoning_effort_variants": [{ "tier": "low" }] } } },
            { "id": "muse-ember-1.2", "metadata": { "muse-code": { "reasoningEffortVariants": [{ "tier": "medium", "label": "Medium" }, { "tier": "max" }, { "tier": "turbo" }] } } },
            { "id": "muse-ember-1.3", "metadata": { "muse-code": { "reasoning_effort_variants": ["high", { "effort": "low" }] } } },
            { "id": "muse-spark-1.4", "display_name": "Muse Spark 1.4", "limit": { "context": 400000, "output": 64000 },
              "metadata": { "muse-code": { "name": "muse-spark-1.4", "variants": [], "reasoningEffortVariants": [{ "tier": "xhigh" }], "limit": { "context": 0, "output": 0 } } } },
            { "id": "muse-hidden", "is_hidden": true, "metadata": { "muse-code": { "background_agent_model": "muse-wonder-1.1" } } },
            { "id": "muse-plain" }
        ] }));
        let by = |id: &str| found.iter().find(|f| f.name == id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(by("muse-wonder-1.1").efforts, ["low", "medium", "high", "xhigh", "max"], "`variants` first, whole");
        assert_eq!(by("muse-ember-1.2").efforts, ["medium", "max"], "`{{tier}}` objects, known ones alone");
        assert_eq!(by("muse-ember-1.2").supports_reasoning, Some(true));
        assert_eq!(by("muse-ember-1.3").efforts, ["low", "high"]);
        let spark = by("muse-spark-1.4");
        assert_eq!(spark.efforts, ["xhigh"], "an empty `variants` says nothing");
        assert_eq!((spark.display_name.as_deref(), spark.context_window, spark.max_output_tokens), (Some("Muse Spark 1.4"), Some(400_000), Some(64_000)));
        assert!(by("muse-plain").efforts.is_empty(), "none said: the family's ladder stands");
        assert!(!found.iter().any(|f| f.name == "muse-hidden"), "hidden by the entry's own word");
        assert_eq!(by("muse-wonder-1.1").small_fast, None, "a hidden model's background agent says nothing");
        assert_eq!(hidden_in_muse(&json!({ "data": [{ "id": "muse-hidden", "is_hidden": true }] })), ["muse-hidden"]);
    }

    /// Meta's live list named `muse-wonder-full-1.0-contributor`
    /// `muse-wonder-1.0-contributor`, the id of another model it lists: two
    /// rows showed alike. A display name that is another model's id or
    /// name, or that two models share (trimmed, case aside), is cleared, so
    /// each shows its own id; distinct ones stand.
    #[test]
    fn metas_muse_list_never_names_two_models_alike() {
        let found = from_muse(&json!({ "data": [
            { "id": "muse-wonder-1.0-contributor", "metadata": { "muse-code": { "name": "muse-wonder-1.0-contributor" } } },
            { "id": "muse-wonder-full-1.0-contributor", "display_name": "muse-wonder-1.0-contributor" },
            { "id": "muse-spark-1.5", "metadata": { "muse-code": { "name": "Muse Spark" } } },
            { "id": "muse-spark-1.5-preview", "metadata": { "muse-code": { "name": " muse spark " } } },
            { "id": "muse-ember-2.0", "metadata": { "muse-code": { "name": "MUSE-WONDER-1.0" } } },
            { "id": "muse-wonder-1.0", "metadata": { "muse-code": { "name": "Muse Wonder 1.0 (Long)" } } },
            { "id": "muse-wonder-1.1", "metadata": { "muse-code": { "name": "Muse Wonder 1.1" } } },
            { "id": "muse-spark-2.0", "metadata": { "muse-code": { "name": "MUSE-SPARK-2.0" } } }
        ] }));
        let named = |id: &str| found.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("{id}")).display_name.as_deref();
        assert_eq!((named("muse-wonder-1.0-contributor"), named("muse-spark-2.0")), (None, None), "a name that is its own id, case aside, says nothing");
        assert_eq!(named("muse-wonder-full-1.0-contributor"), None, "another model's id is no name for this one");
        assert_eq!((named("muse-spark-1.5"), named("muse-spark-1.5-preview")), (None, None), "a name two models share names neither");
        assert_eq!(named("muse-ember-2.0"), None, "another model's id, case aside");
        assert_eq!((named("muse-wonder-1.0"), named("muse-wonder-1.1")), (Some("Muse Wonder 1.0 (Long)"), Some("Muse Wonder 1.1")), "distinct names stand");
        let mut shown: Vec<String> = found.iter().map(|f| f.display_name.clone().unwrap_or_else(|| f.name.clone()).to_lowercase()).collect();
        shown.sort();
        shown.dedup();
        assert_eq!(shown.len(), found.len(), "every row shows apart");
    }

    fn muse_key_of(key: &str) -> MuseKey {
        MuseKey { key: key.into(), origin: "https://api.meta.ai".into() }
    }

    /// A refused key is minted again once, and the list asked for again
    /// with the new key; refused again, or with no new key, it is refused.
    #[tokio::test]
    async fn a_refused_muse_key_is_minted_again_once_and_the_list_asked_again() {
        use std::sync::Mutex;
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let list = muse_list().to_string();
        let get = |answers: &'static [(&'static str, u16)]| {
            let (asked, list) = (asked.clone(), list.clone());
            move |key: MuseKey| {
                let (asked, list) = (asked.clone(), list.clone());
                async move {
                    asked.lock().unwrap().push(key.key.clone());
                    let status = answers.iter().find(|(k, _)| *k == key.key).map_or(500, |(_, s)| *s);
                    Ok((status, Bytes::from(list)))
                }
            }
        };
        let reminted: Arc<Mutex<Vec<String>>> = Arc::default();
        let remint = |to: Option<&'static str>| {
            let reminted = reminted.clone();
            move |refused: MuseKey| async move {
                reminted.lock().unwrap().push(refused.key);
                Ok(to.map(muse_key_of))
            }
        };

        // Refused, minted again, and listed with the new key.
        let answer = muse_listed(muse_key_of("mk-old"), get(&[("mk-old", 401), ("mk-new", 200)]), remint(Some("mk-new"))).await.unwrap();
        assert_eq!(from_muse(&answer).len(), 4);
        assert_eq!(*asked.lock().unwrap(), ["mk-old", "mk-new"]);
        assert_eq!(*reminted.lock().unwrap(), ["mk-old"]);

        // Listed at once: never minted again.
        asked.lock().unwrap().clear();
        reminted.lock().unwrap().clear();
        assert!(muse_listed(muse_key_of("mk-live"), get(&[("mk-live", 200)]), remint(Some("never"))).await.is_ok());
        assert_eq!((asked.lock().unwrap().len(), reminted.lock().unwrap().len()), (1, 0));

        // Refused (401) with no new key: refused, asked once.
        asked.lock().unwrap().clear();
        reminted.lock().unwrap().clear();
        let why = muse_listed(muse_key_of("mk-old"), get(&[("mk-old", 401)]), remint(None)).await.unwrap_err();
        assert!(why.contains("refused") && why.contains("401"), "{why}");
        assert_eq!((asked.lock().unwrap().clone(), reminted.lock().unwrap().len()), (vec!["mk-old".to_owned()], 1));

        // A 403 is no word on the key (the plan's, the region's): never
        // minted again for, only said.
        asked.lock().unwrap().clear();
        reminted.lock().unwrap().clear();
        let why = muse_listed(muse_key_of("mk-live"), get(&[("mk-live", 403)]), remint(Some("never"))).await.unwrap_err();
        assert_eq!(why, "its models answered 403");
        assert_eq!((asked.lock().unwrap().clone(), reminted.lock().unwrap().len()), (vec!["mk-live".to_owned()], 0));
        // Nor where a new key answers 403: only said.
        asked.lock().unwrap().clear();
        reminted.lock().unwrap().clear();
        let why = muse_listed(muse_key_of("mk-old"), get(&[("mk-old", 401), ("mk-new", 403)]), remint(Some("mk-new"))).await.unwrap_err();
        assert_eq!(why, "its models answered 403");
        assert_eq!((asked.lock().unwrap().len(), reminted.lock().unwrap().len()), (2, 1));

        // Refused again with the new key: refused, minted once alone.
        asked.lock().unwrap().clear();
        reminted.lock().unwrap().clear();
        let why = muse_listed(muse_key_of("mk-old"), get(&[("mk-old", 401), ("mk-new", 401)]), remint(Some("mk-new"))).await.unwrap_err();
        assert!(why.contains("even to a new key"), "{why}");
        assert_eq!((asked.lock().unwrap().len(), reminted.lock().unwrap().len()), (2, 1));

        // A mint that fails says why.
        let failing = |_: MuseKey| async { Err::<Option<MuseKey>, String>("Muse Code refused the sign-in (401): sign in again".into()) };
        assert!(muse_listed(muse_key_of("mk-old"), get(&[("mk-old", 401)]), failing).await.unwrap_err().contains("sign in again"));
        // Not the list: its status.
        let why = muse_listed(muse_key_of("mk"), get(&[("mk", 503)]), remint(None)).await.unwrap_err();
        assert!(why.contains("503"), "{why}");
    }

    fn muse_held(key: Option<&str>, base: &str, expires_at: i64) -> Held {
        let mut held = Held::from_secret("meta-oidc-secret");
        held.provider = Some("muse".into());
        held.expires_at = Some(expires_at);
        held.api_key = key.map(str::to_owned);
        held.api_base_url = Some(format!("{base}/v1"));
        held.key_minted_at_ms = Some(NOW_MUSE - 1_000);
        held.key_expires_at = Some(NOW_MUSE + 3_600_000);
        held
    }

    const NOW_MUSE: i64 = 1_900_000_000_000;

    /// Muse Code's models are asked for at Meta's origin with the minted key
    /// and Muse Code's user agent: never the sign-in's own token. A key just
    /// minted and refused is not minted again at once; a lapsed sign-in with
    /// no key asks nothing.
    #[tokio::test]
    async fn muse_codes_models_are_asked_with_the_minted_key_and_its_user_agent_alone() {
        let dir = scratch("muse");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let list = muse_list().to_string();
        let (base, seen) = crate::cloudcode::tests::fake(move |seen| match (seen.path.as_str(), seen.header("authorization")) {
            ("/muse-code/models", Some("Bearer mk-live")) => (200, list.clone()),
            ("/muse-code/models", _) => (401, json!({ "error": { "message": "invalid key" } }).to_string()),
            _ => (404, "{}".into()),
        })
        .await;
        let clock = ManualClock::at(NOW_MUSE);
        let muse = view("Muse", "muse", "responses", "https://api.meta.ai");
        keys.put_secret(&muse.credential, &muse_held(Some("mk-live"), &base, NOW_MUSE + 3_600_000).to_secret(), 1).unwrap();
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(NOW_MUSE)), vec![muse.clone()]);
        let descriptor = crate::providers::registry().find("muse").unwrap();
        assert!(lists_models(&descriptor), "the hub asks Muse Code for its models");

        let (found, hidden) = ask(&feed, &clock, &muse, &descriptor).await.unwrap();
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["muse-wonder-1.0", "muse-spark-1.3", "muse-ember-1.1", "no-metadata"]);
        assert_eq!(hidden, ["assetgen-image-2", "muse-wonder-1.0-contributor", "muse-preview"]);
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            let asked = &seen[0];
            assert_eq!(asked.path, "/muse-code/models");
            assert_eq!(asked.header("authorization"), Some("Bearer mk-live"));
            assert_eq!(asked.header("accept"), Some("application/json"));
            assert_eq!(asked.header("user-agent"), descriptor.user_agent().as_deref());
            assert!(asked.header("user-agent").is_some_and(|ua| ua.starts_with("muse-code/")));
            assert!(asked.headers.iter().all(|(_, v)| !v.contains("meta-oidc-secret")), "never the sign-in's own token");
        }

        // A key minted just now and refused: not minted again at once, refused.
        seen.lock().unwrap().clear();
        keys.put_secret(&muse.credential, &muse_held(Some("mk-refused"), &base, NOW_MUSE + 3_600_000).to_secret(), 1).unwrap();
        let why = ask(&feed, &clock, &muse, &descriptor).await.unwrap_err();
        assert!(why.contains("refused"), "{why}");
        assert_eq!(seen.lock().unwrap().len(), 1, "asked once");

        // A lapsed sign-in with no key: nothing is asked, with no token.
        seen.lock().unwrap().clear();
        keys.put_secret(&muse.credential, &muse_held(None, &base, NOW_MUSE - 1).to_secret(), 1).unwrap();
        assert!(ask(&feed, &clock, &muse, &descriptor).await.is_err());
        assert!(seen.lock().unwrap().is_empty(), "never asked with the sign-in's own token");

        // A key named at an address not Meta's own is never sent there.
        let mut elsewhere = muse_held(Some("mk-live"), "https://models.example", NOW_MUSE + 3_600_000);
        elsewhere.key_minted_at_ms = Some(NOW_MUSE - 1_000);
        keys.put_secret(&muse.credential, &elsewhere.to_secret(), 1).unwrap();
        assert!(ask(&feed, &clock, &muse, &descriptor).await.is_err());
        assert!(seen.lock().unwrap().is_empty());

        // A descriptor's path that would name another host: the key is
        // never sent anywhere.
        keys.put_secret(&muse.credential, &muse_held(Some("mk-live"), &base, NOW_MUSE + 3_600_000).to_secret(), 1).unwrap();
        for path in ["@evil.example/x", "//evil.example/x", "https://evil.example/x", "/x@evil.example", "x", "/a b", "/a\\b"] {
            let mut sly = (*descriptor).clone();
            sly.quota.as_mut().unwrap().models = Some(path.into());
            let why = ask(&feed, &clock, &muse, &sly).await.unwrap_err();
            assert!(why.contains("not a path"), "{path}: {why}");
        }
        assert!(seen.lock().unwrap().is_empty(), "never asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Muse Code key's `Debug` never shows the key.
    #[test]
    fn a_muse_key_never_shows_in_debug() {
        let shown = format!("{:?}", muse_key_of("mk-secret-key"));
        assert!(!shown.contains("mk-secret-key") && shown.contains("https://api.meta.ai"), "{shown}");
    }

    /// Meta's list: a path alone is joined to the key's origin; anything
    /// that would name another authority is refused.
    #[test]
    fn muses_models_url_is_a_path_at_the_keys_own_origin() {
        let descriptor = crate::providers::registry().find("muse").unwrap();
        let key = muse_key_of("mk");
        assert_eq!(muse_models_url(&key, "/muse-code/models", &descriptor).unwrap(), "https://api.meta.ai/muse-code/models");
        for path in ["@evil.example/x", "//evil.example/x", "https://evil.example/x", "/x@evil", "", "muse-code/models", "/a\tb"] {
            assert!(muse_models_url(&key, path, &descriptor).is_err(), "{path}");
        }
        let elsewhere = MuseKey { key: "mk".into(), origin: "https://models.example".into() };
        assert!(muse_models_url(&elsewhere, "/muse-code/models", &descriptor).is_err(), "never another provider's host");
    }

    /// The key refused (401) and its mint refused too (the sign-in has
    /// lapsed): the account needs signing in again. A 403 is only said:
    /// never minted again for, never signed out.
    #[tokio::test]
    async fn a_muse_401_whose_mint_is_refused_signs_out_and_a_403_never_does() {
        let dir = scratch("muse-status");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let (base, seen) = crate::cloudcode::tests::fake(move |seen| match (seen.path.as_str(), seen.header("authorization")) {
            ("/muse-code/models", Some("Bearer mk-forbidden")) => (403, json!({ "error": { "message": "not in your region" } }).to_string()),
            ("/muse-code/models", _) => (401, json!({ "error": { "message": "invalid key" } }).to_string()),
            _ => (404, "{}".into()),
        })
        .await;
        let clock = ManualClock::at(NOW_MUSE);
        let muse = view("Muse", "muse", "responses", "https://api.meta.ai");
        let descriptor = crate::providers::registry().find("muse").unwrap();
        let state = |feed: &Feed| feed.accounts_now().iter().find(|a| a.name == "Muse").map(|a| a.state);

        // 403 with a good sign-in and an old key: said, nothing minted, the
        // account as it was.
        let mut forbidden = muse_held(Some("mk-forbidden"), &base, NOW_MUSE + 3_600_000);
        forbidden.key_minted_at_ms = Some(NOW_MUSE - 3_600_000);
        keys.put_secret(&muse.credential, &forbidden.to_secret(), 1).unwrap();
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(NOW_MUSE)), vec![muse.clone()]);
        let before = state(&feed);
        assert_ne!(before, Some(AccountState::SignIn));
        let why = ask(&feed, &clock, &muse, &descriptor).await.unwrap_err();
        assert_eq!(why, "its models answered 403");
        assert_eq!(state(&feed), before, "a 403 never signs out");
        assert_eq!(feed.held_of(&muse).unwrap().0.api_key.as_deref(), Some("mk-forbidden"), "never minted again");
        assert_eq!(seen.lock().unwrap().len(), 1, "asked once");

        // 401 on a key minted long ago, its sign-in lapsed: minting again is
        // refused, and the account needs signing in again.
        seen.lock().unwrap().clear();
        let mut lapsed = muse_held(Some("mk-old"), &base, NOW_MUSE - 1);
        lapsed.key_minted_at_ms = Some(NOW_MUSE - 3_600_000);
        keys.put_secret(&muse.credential, &lapsed.to_secret(), 1).unwrap();
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(NOW_MUSE)), vec![muse.clone()]);
        let why = ask(&feed, &clock, &muse, &descriptor).await.unwrap_err();
        assert!(why.contains("sign in again"), "{why}");
        assert_eq!(state(&feed), Some(AccountState::SignIn), "learned: sign in again");
        assert_eq!(seen.lock().unwrap().len(), 1, "never asked again with no new key");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PDFs, audio and video as each listing says them (deny by default):
    /// Codex's `input_modalities`, models.dev's `modalities.input` (OpenCode),
    /// Meta's; `attachment` alone says nothing of which; no list, nothing.
    #[test]
    fn each_listing_says_which_media_a_model_takes() {
        let codex = from_codex(&json!({ "models": [
            { "slug": "gpt-6-codex", "input_modalities": ["text", "image"] },
            { "slug": "gpt-6-omni", "input_modalities": ["text", "image", "audio", "pdf"] },
            { "slug": "gpt-6-plain" }
        ] }));
        let media = |f: &FoundModel| (f.supports_pdf, f.supports_audio, f.supports_video);
        assert_eq!(media(&codex[0]), (Some(false), Some(false), Some(false)));
        assert_eq!(media(&codex[1]), (Some(true), Some(true), Some(false)));
        assert_eq!(media(&codex[2]), (None, None, None));
        let catalog = json!({ "lab": { "models": {
            "omni": { "attachment": true, "modalities": { "input": ["text", "image", "pdf", "audio", "video"] } },
            "attach": { "attachment": true },
            "texty": { "modalities": { "input": ["text"] } }
        } } });
        let found = from_opencode(&json!({ "providers": { "lab": {} } }), &catalog);
        let by = |id: &str| media(found.iter().find(|f| f.id == id).unwrap());
        assert_eq!(by("lab/omni"), (Some(true), Some(true), Some(true)));
        assert_eq!(by("lab/attach"), (None, None, None), "`attachment` says nothing of which");
        assert_eq!(by("lab/texty"), (Some(false), Some(false), Some(false)));
        let muse = from_muse(&json!({ "data": [{ "id": "muse-omni", "metadata": { "muse-code": { "modalities": { "input": ["text", "image", "video"] } } } }] }));
        assert_eq!(media(&muse[0]), (Some(false), Some(false), Some(true)));
    }

    // ------------------------------------------- OpenCode

    fn catalog() -> Value {
        json!({
            "opencode-go": { "id": "opencode-go", "models": {
                "deepseek-v4.1-flash": { "id": "deepseek-v4.1-flash", "name": "DeepSeek V4.1 Flash", "reasoning": true, "tool_call": true, "attachment": false,
                    "modalities": { "input": ["text"], "output": ["text"] }, "limit": { "context": 1000000, "output": 64000 },
                    "reasoning_options": [{ "type": "effort", "values": ["low", "medium", "high", "turbo"] }] },
                "kimi-k3": { "id": "kimi-k3", "name": "Kimi K3", "tool_call": true, "modalities": { "input": ["text", "image"] }, "limit": { "context": 256000, "output": 32000 } },
                "glm-6": { "id": "glm-6", "name": "GLM 6" }
            } },
            "opencode": { "id": "opencode", "models": {
                "subq-savant-1.4-free": { "id": "subq-savant-1.4-free", "name": "SubQ Savant 1.4", "reasoning": false, "tool_call": true, "attachment": true, "limit": { "context": 200000, "output": 16000 } },
                "kimi-k3": { "id": "kimi-k3", "name": "Kimi K3" },
                "big-paid-model": { "id": "big-paid-model", "name": "Big" }
            } },
            "anthropic": { "id": "anthropic", "models": { "claude-opus-5-5": { "id": "claude-opus-5-5" } } }
        })
    }

    fn go_config() -> Value {
        json!({ "providers": {
            "opencode": { "models": { "big-paid-model": { "disabled": true } } },
            "opencode-go": { "models": { "glm-6": { "disabled": true }, "kimi-k3": { "disabled": false } } }
        } })
    }

    /// Go's models first, then OpenCode's own, each named as OpenCode
    /// names it, with what models.dev says each can do; those the config
    /// turned off, and providers it does not name, are left out.
    #[test]
    fn opencodes_models_are_its_configs_providers_over_models_dev_less_those_turned_off() {
        let found = from_opencode(&go_config(), &catalog());
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["opencode-go/deepseek-v4.1-flash", "opencode-go/kimi-k3", "opencode/kimi-k3", "opencode/subq-savant-1.4-free"]);
        assert!(found.iter().all(|f| f.name == f.id), "the name is OpenCode's own `<provider>/<model>`");
        assert!(found.iter().all(|f| f.id.split_once('/').is_some_and(|(p, m)| !p.is_empty() && !m.is_empty())));
        let by = |id: &str| found.iter().find(|f| f.id == id).unwrap();
        let flash = by("opencode-go/deepseek-v4.1-flash");
        assert_eq!(flash.display_name.as_deref(), Some("DeepSeek V4.1 Flash"));
        assert_eq!((flash.context_window, flash.max_output_tokens), (Some(1_000_000), Some(64_000)));
        assert_eq!((flash.supports_reasoning, flash.supports_tools, flash.supports_vision), (Some(true), Some(true), Some(false)));
        assert_eq!(flash.efforts, ["low", "medium", "high"], "known efforts alone");
        assert_eq!(by("opencode-go/kimi-k3").supports_vision, Some(true), "an image among its inputs");
        assert_eq!(by("opencode/subq-savant-1.4-free").supports_vision, Some(true), "it takes attachments");
        assert_eq!(by("opencode/kimi-k3").supports_vision, None, "nothing said");
        // A Free account's config names `opencode` alone; one naming none, the same.
        let free = from_opencode(&json!({ "providers": { "opencode": { "models": { "big-paid-model": { "disabled": true } } } } }), &catalog());
        assert_eq!(free.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["opencode/kimi-k3", "opencode/subq-savant-1.4-free"]);
        let bare = from_opencode(&json!({}), &catalog());
        assert_eq!(bare.len(), 3);
        assert!(bare.iter().all(|f| f.id.starts_with("opencode/")));
        // A provider models.dev does not list gives nothing.
        assert!(from_opencode(&json!({ "providers": { "nowhere": {} } }), &catalog()).is_empty());
        assert!(lists_models(&crate::providers::registry().find("opencode").unwrap()));
    }

    /// Only OpenCode's own providers and those its config names are kept of
    /// the catalog; a later config naming another reads it again.
    #[test]
    fn only_opencodes_providers_and_those_named_are_kept_of_the_catalog() {
        let Value::Object(whole) = catalog() else { panic!() };
        let (providers, cut) = cut_catalog(&whole, &["opencode".to_owned()]);
        assert_eq!(cut.as_object().unwrap().keys().collect::<Vec<_>>(), ["opencode", "opencode-go"], "never anthropic's");
        assert!(providers.contains("opencode-go") && !providers.contains("anthropic"));
        let (providers, cut) = cut_catalog(&whole, &["anthropic".to_owned(), "nowhere".to_owned()]);
        assert_eq!(cut.as_object().unwrap().len(), 3);
        assert!(providers.contains("nowhere"), "one asked for and not there is not asked for again");
    }

    #[test]
    fn models_dev_is_read_over_https_or_from_this_machine_only() {
        for ok in ["https://models.dev/api.json", "http://127.0.0.1:9/api.json", "http://localhost:9/api.json"] {
            assert!(catalog_address_ok(ok), "{ok}");
        }
        for bad in ["http://models.dev/api.json", "https://user@models.dev/api.json", "ftp://models.dev/api.json", "file:///etc/passwd", "not a url", "http://10.0.0.2/api.json"] {
            assert!(!catalog_address_ok(bad), "{bad}");
        }
        assert_eq!(MODELS_DEV_MOST, 16 * 1024 * 1024);
    }

    /// The console is asked with the token, the org and OpenCode's user
    /// agent; models.dev with no token and no org at all, once in its
    /// keeping time however many accounts ask.
    #[tokio::test]
    async fn opencodes_models_are_asked_with_the_org_and_models_dev_is_never_sent_the_token() {
        let (base, seen) = crate::cloudcode::tests::fake(|s| {
            if s.path == "/console/api/v2/config" {
                (200, go_config().to_string())
            } else if s.path == "/api.json" {
                (200, catalog().to_string())
            } else {
                (404, "{}".into())
            }
        })
        .await;
        let d = crate::providers::registry().find("opencode").unwrap();
        let client = crate::decisions::https(&[]).unwrap();
        let url = format!("{base}/api.json");
        let found = ask_opencode(&client, &d, &base, "oc-secret-token", Some("org_1"), &url).await.unwrap();
        assert_eq!(found.len(), 4);
        let again = ask_opencode(&client, &d, &base, "oc-secret-token", Some("org_1"), &url).await.unwrap();
        assert_eq!(again, found);
        {
            let seen = seen.lock().unwrap();
            let configs: Vec<_> = seen.iter().filter(|s| s.path == "/console/api/v2/config").collect();
            assert_eq!(configs.len(), 2);
            assert!(configs.iter().all(|c| c.header("authorization") == Some("Bearer oc-secret-token") && c.header("x-org-id") == Some("org_1") && c.header("user-agent") == Some("opencode/2.0.22")));
            let catalogs: Vec<_> = seen.iter().filter(|s| s.path == "/api.json").collect();
            assert_eq!(catalogs.len(), 1, "kept, not read again");
            let asked = catalogs[0];
            assert_eq!(asked.header("authorization"), None, "never the token");
            assert!(asked.headers.iter().all(|(n, v)| !n.contains("org") && !v.contains("oc-secret-token") && !v.contains("org_1")), "{:?}", asked.headers);
            assert_eq!(asked.header("user-agent"), Some("opencode/2.0.22"));
        }
        // A config naming a provider the catalog was not cut to reads it again.
        let other = crate::cloudcode::tests::fake(|s| {
            if s.path == "/console/api/v2/config" {
                (200, json!({ "providers": { "anthropic": {} } }).to_string())
            } else {
                (404, "{}".into())
            }
        })
        .await;
        let found = ask_opencode(&client, &d, &other.0, "t", None, &url).await.unwrap();
        assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["anthropic/claude-opus-5-5"]);
        assert_eq!(seen.lock().unwrap().iter().filter(|s| s.path == "/api.json").count(), 2, "read again for the provider it lacked");
        // A config refused is said, and a console that is not OpenCode's is never asked.
        let (refusing, _) = crate::cloudcode::tests::fake(|_| (401, "{}".into())).await;
        assert!(ask_opencode(&client, &d, &refusing, "t", None, &url).await.unwrap_err().contains("refused"));
        assert!(ask_opencode(&client, &d, "https://evil.example", "t", None, &url).await.is_err());
        assert!(ask_opencode(&client, &d, &base, "t", None, "http://models.dev/api.json").await.is_err(), "plain HTTP elsewhere");
    }
}
