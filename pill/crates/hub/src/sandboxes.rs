//! Sandbox providers' plugins (`docs/pill-sandbox-plugin-spec.md`).
//!
//! A plugin is a program the hub runs, one command per call, reading one
//! JSON object from its stdout. An integrated provider is a plugin too:
//! `boat.dev` is `pill-sandbox-boat` on the hub's path.
//!
//! How a plugin is run:
//!
//! - Its environment is cleared: it is given `PATH`, `HOME`, `TMPDIR` and
//!   `LANG` from the hub's own, and its secret, nothing else. The kept
//!   secret a provider names is given as `PILL_SANDBOX_CREDENTIAL`, and
//!   under the name its `describe` declares when it declares one. A plugin
//!   that declares several names is given it as `PILL_SANDBOX_CREDENTIAL`
//!   alone: a provider has one kept secret, and the hub does not guess
//!   which of the names it is.
//! - It runs in its own process group, and the whole group is killed when
//!   the call ends: by its deadline, when the call is dropped, and once it
//!   exited, so nothing it started outlives it.
//! - At most 4 MiB of stdout and of stderr are read. An answer longer than
//!   that is refused; stderr past it is dropped.
//! - Anything it printed of a secret it was given is redacted, from stdout,
//!   stderr and the error it answered; an answer that held one is dropped.
//! - A sandbox's id is never taken for an option: it comes after `--`, and
//!   one that starts with `-` or holds a line break or NUL is refused.
//!
//! What the record keeps of a provider is only what it reports; its
//! sandboxes are read from it when they are looked at, paged here, and
//! never kept.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::link_tokens::{self, OpenKey};
use pill_proto::reads::{SandboxList, SandboxesList};
use pill_proto::{SandboxCapabilities, SandboxFields, SandboxKind, SandboxProvider, SandboxProviderId, SandboxResources};
use serde_json::{json, Value};

use crate::keys::Keys;

/// How long `describe` may take, as the spec says; a little more at work,
/// where a cold start counts.
pub const DESCRIBE_WITHIN: Duration = Duration::from_secs(2);
const DESCRIBE_AT_WORK: Duration = Duration::from_secs(5);
/// Any other call.
const CALL_WITHIN: Duration = Duration::from_secs(30);
/// The most items read through a list's pages.
pub const LIST_MOST: usize = 5000;
/// The most pages a list is followed through, and how long all of them may
/// take together.
pub const PAGES_MOST: usize = 500;
pub const PAGES_WITHIN: Duration = Duration::from_secs(60);
/// The most of its stdout, and of its stderr, read from one call.
pub const OUTPUT_MOST: usize = 4 * 1024 * 1024;
/// How long what a plugin started may hold its output open once it exited.
const AFTER_EXIT: Duration = Duration::from_secs(2);
/// The hub's own environment a plugin is given; nothing else of it.
const BASELINE: [&str; 4] = ["PATH", "HOME", "TMPDIR", "LANG"];
/// The name a provider's kept secret is always given under.
pub const CREDENTIAL_VAR: &str = "PILL_SANDBOX_CREDENTIAL";
/// What a secret a plugin printed back is shown as.
const REDACTED: &str = "[redacted]";
/// A list is read again after this long.
pub(crate) const LIST_FRESH: Duration = Duration::from_secs(10);
const PER_PAGE: u32 = 10;
const PER_PAGE_MOST: u32 = 50;

/// A private address into a sandbox (v1.2 `endpoint`): its URL and the
/// headers every request to it carries; and (v1.4) when it stops working,
/// in milliseconds, and what ends it, where its plugin says. Its `Debug`
/// shows no header's value, nor the URL's key.
#[derive(Clone, PartialEq, Eq)]
pub struct SandboxEndpoint {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub expires_at: Option<i64>,
    pub lifetime: Option<String>,
}

impl std::fmt::Debug for SandboxEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.keys().map(String::as_str).collect();
        f.debug_struct("SandboxEndpoint").field("url", &redact_token(&self.url)).field("headers", &names).field("expires_at", &self.expires_at).field("lifetime", &self.lifetime).finish()
    }
}

impl SandboxEndpoint {
    /// Its header values: secrets, never in an error.
    pub fn secrets(&self) -> Vec<&str> {
        self.headers.values().map(String::as_str).collect()
    }
}

/// What `endpoint-revoke` (v1.4) did: no private link to the port made
/// before works now; `was_open`, whether there was one to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointRevoked {
    pub port: u16,
    pub public: bool,
    pub revoked: bool,
    pub was_open: bool,
}

/// The longest word an endpoint's `lifetime` is.
pub const ENDPOINT_LIFETIME_CHARS_MOST: usize = 32;

/// An endpoint's `expires_at` (v1.4) as it is shown: a time after 1970, in
/// milliseconds. Anything else is none said, never a refusal: the address
/// works all the same.
fn endpoint_expires_at(said: &Value) -> Option<i64> {
    said.as_i64().filter(|at| *at > 0)
}

/// An endpoint's `lifetime` (v1.4) as it is shown: one short word of
/// `[a-z0-9_-]`, so nothing else a plugin says (a key least of all) is
/// ever passed on as one. Anything else is none said, never a refusal.
fn endpoint_lifetime(said: &Value) -> Option<String> {
    let word = said.as_str()?.trim();
    let ok = (1..=ENDPOINT_LIFETIME_CHARS_MOST).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    ok.then(|| word.to_owned())
}

/// The most headers a private endpoint may ask for, and bytes of one.
pub const ENDPOINT_HEADERS_MOST: usize = 16;
pub const ENDPOINT_HEADER_BYTES_MOST: usize = 4_096;

/// Headers a private endpoint may never set: the hub's own, and those that
/// make the connection what it is (with every `Sec-WebSocket-*` and
/// `Proxy-*`).
pub const FORBIDDEN_ENDPOINT_HEADERS: [&str; 9] = ["x-pill-sandbox-secret", "host", "upgrade", "connection", "content-length", "transfer-encoding", "keep-alive", "te", "trailer"];

/// An endpoint's `headers` checked: an object of at most
/// [`ENDPOINT_HEADERS_MOST`] header names (letters, digits and `-`, none
/// forbidden) to values a header can carry, of at most
/// [`ENDPOINT_HEADER_BYTES_MOST`] bytes each. None said: none. No value is
/// ever in the refusal.
pub fn endpoint_headers(said: &Value) -> Result<BTreeMap<String, String>, String> {
    let map = match said {
        Value::Null => return Ok(BTreeMap::new()),
        Value::Object(map) => map,
        _ => return Err("endpoint: `headers` is an object of header names to values".into()),
    };
    if map.len() > ENDPOINT_HEADERS_MOST {
        return Err(format!("endpoint: at most {ENDPOINT_HEADERS_MOST} headers"));
    }
    let mut headers = BTreeMap::new();
    for (name, value) in map {
        let lower = name.to_ascii_lowercase();
        let token = !name.is_empty() && name.len() <= 100 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !token || hyper::header::HeaderName::from_bytes(name.as_bytes()).is_err() {
            return Err("endpoint: a header name is letters, digits and `-`".into());
        }
        if FORBIDDEN_ENDPOINT_HEADERS.contains(&lower.as_str()) || lower.starts_with("sec-websocket-") || lower.starts_with("proxy-") {
            return Err(format!("endpoint: the header `{name}` is the hub's own to send"));
        }
        let Some(value) = value.as_str() else { return Err(format!("endpoint: the header `{name}` is text")) };
        if value.is_empty() || value.len() > ENDPOINT_HEADER_BYTES_MOST || hyper::header::HeaderValue::from_str(value).is_err() {
            return Err(format!("endpoint: the header `{name}`'s value is 1 to {ENDPOINT_HEADER_BYTES_MOST} bytes a header can carry"));
        }
        if headers.keys().any(|k: &String| k.eq_ignore_ascii_case(name)) {
            return Err(format!("endpoint: the header `{name}` is said twice"));
        }
        headers.insert(name.clone(), value.to_owned());
    }
    Ok(headers)
}

/// What a plugin says of itself.
#[derive(Clone, Debug)]
pub struct Described {
    pub name: String,
    pub secrets: Vec<String>,
    pub fields: SandboxFields,
    /// Where the provider is set up, where it says (`setup_url`).
    pub setup_url: Option<String>,
    /// The plan its account is on and what it allows, where it says
    /// (`tier`, the same `PluginTier` a channel plugin's `health` gives).
    pub tier: Option<pill_proto::PluginTier>,
    /// The optional options of `create` it takes (`create`): `project`,
    /// `ttl`. pill passes only these, so a plugin that takes none is never
    /// given an option it does not know.
    pub create: Vec<String>,
    /// What its sandboxes can do (v1.1): `capabilities.endpoint` and
    /// `.resume` as it says them, `isolated` when its `create` takes
    /// `--isolated`. All false for a v1 plugin.
    pub capabilities: SandboxCapabilities,
    /// Its sizes and GPUs (v1.2 `resources`): none from an older plugin.
    pub resources: SandboxResources,
    /// Its sandboxes are reached only on a server bound to every interface
    /// (v1.2 `capabilities.bind_all_interfaces`).
    pub binds_all: bool,
}

/// The optional options of `create` a plugin may say it takes. A heavy job
/// passes `project` and `ttl`, `from` when it names a warm base, and
/// `isolated` and `inbound` (the provider's most closed mode) wherever the
/// plugin takes them, `ephemeral` unless it keeps its sandbox, v1.2 `size`,
/// `vcpu`, `ram_gb` and `gpu` when it asks them, and v1.3 `os` for a macOS
/// job ([`JobRun::create_args`]); a thread's sandbox as it asks
/// ([`thread_create_args`]), never sized, never macOS and never ephemeral.
pub const CREATE_OPTIONS: [&str; 12] = ["project", "ttl", "from", "inbound", "isolated", "size", "vcpu", "ram_gb", "gpu", "os", "job", "ephemeral"];

/// The environment variable a long v1.1 call is told its time in, so the
/// plugin answers before the hub stops waiting.
pub const TIMEOUT_VAR: &str = "PILL_SANDBOX_TIMEOUT_S";

/// The environment variable `resume` is told a keep-alive time in (as
/// `pill_sandbox_sdk::TTL_VAR`): the seconds from now a sandbox's
/// auto-stop is moved to at least, once it runs, by a plugin that takes a
/// time to live (`create --ttl`). A plugin that cannot ignores it.
pub const TTL_VAR: &str = "PILL_SANDBOX_TTL_S";

/// What one call of a plugin gave: its output with any secret it was given
/// redacted, and whether it printed one.
#[derive(Debug)]
pub struct Called {
    pub code: Option<i32>,
    pub out: Value,
    pub stdout: String,
    pub stderr: String,
    pub leaked: bool,
}

/// Each provider's lists as last read (by its id, and whether warm), and
/// when; and how many times each provider's lists were forgotten, so a read
/// begun before a create or destroy never puts back what it saw.
#[derive(Default)]
struct Lists {
    entries: HashMap<(String, bool), (Instant, Vec<Value>)>,
    gen: HashMap<String, u64>,
    /// When each provider's list was last read again for a sandbox its kept
    /// one did not show ([`Sandboxes::member_item_for_lookup`]). Let go when
    /// its lists are forgotten for a change there, never by that read itself.
    last_miss_refresh: HashMap<String, Instant>,
}

impl Lists {
    fn gen_of(&self, provider_id: &str) -> u64 {
        self.gen.get(provider_id).copied().unwrap_or(0)
    }

    /// Lets go of a provider's lists, and of any read of them still under way.
    fn forget(&mut self, provider_id: &str) {
        let gen = self.gen.entry(provider_id.to_owned()).or_insert(0);
        *gen = gen.wrapping_add(1);
        self.entries.retain(|(id, _), _| id != provider_id);
    }
}

/// A cached list's items as they stand `elapsed_s` later: each item's
/// `up_s` (where it is a whole number) grown by that much.
fn advance_up_s(items: &mut [Value], elapsed_s: u64) {
    if elapsed_s == 0 {
        return;
    }
    for item in items {
        if let Value::Object(fields) = item {
            if let Some(up) = fields.get("up_s").and_then(Value::as_u64) {
                fields.insert("up_s".into(), json!(up.saturating_add(elapsed_s)));
            }
        }
    }
}

pub struct Sandboxes {
    keys: Arc<Keys>,
    described: Mutex<HashMap<PathBuf, Described>>,
    lists: Mutex<Lists>,
    /// How many pushes of `pill-node` run at once into each provider's
    /// sandboxes (`crate::sandbox_bin::ensure_in_sandbox`): this hub's own.
    pushes: crate::sandbox_bin::PushLimiter,
    /// Providers lately seen paused by their operator ([`is_provider_paused`]),
    /// each for [`PROVIDER_PAUSE_TTL`] from when it was seen: this hub's
    /// own, never kept.
    paused: Mutex<HashMap<SandboxProviderId, ProviderPause>>,
    /// How often each provider was said not to be paused
    /// ([`Sandboxes::clear_provider_paused`]), by its id: whoever holds a
    /// sighting of a pause is told when it is over. Changed only with
    /// `paused` held, so a sighting and its count are of one moment.
    unpaused: tokio::sync::watch::Sender<HashMap<String, u64>>,
    /// How long a sighting of a pause is kept: [`PROVIDER_PAUSE_TTL`],
    /// shorter in a test alone.
    pause_ttl: Duration,
}

/// A provider seen paused by its operator: its words (secrets redacted)
/// and when.
#[derive(Clone, Debug)]
struct ProviderPause {
    reason: String,
    at: Instant,
}

/// A sighting of a provider's pause as a job holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PauseSeen {
    /// When the sighting is let go.
    pub until: Instant,
    /// How often the provider had been said not to be paused by then: once
    /// [`Sandboxes::provider_unpaused`] says more, this pause is over.
    pub unpaused: u64,
}

/// How long a provider seen paused by its operator is taken as paused
/// with nothing more said of it: long enough that every wake and target
/// read in between skips asking it, short enough that an unpause is seen
/// soon by itself.
pub(crate) const PROVIDER_PAUSE_TTL: Duration = Duration::from_secs(120);

/// Words that say a refusal is for good (the account, its key, its bill,
/// or the one sandbox paused until resumed), never an operator's passing
/// pause of a whole provider.
const PAUSE_NEVER_SAID: &[&str] = &[
    "forbidden",
    "unauthorized",
    "unauthenticated",
    "billing",
    "payment required",
    "insufficient credits",
    "invalid api key",
    "invalid_api_key",
    "sandbox_paused",
    "disabled",
    // The hub's own pause of its pushes, never its provider's.
    crate::sandbox_bin::PUSH_BREAKER_SAID,
];

/// Words that say a provider as a whole is paused by its operator.
const PROVIDER_PAUSE_SAID: &[&str] = &["provider_paused", "paused by operator", "paused by its operator", "paused by its owner", "provider is paused", "is paused and cannot wake"];

/// Whether `why` (an error, any case, its code lost) says its provider is
/// paused by its operator, as Home Sandbox's `provider_paused` does: a
/// pause lifted by the operator, passing. Never one that names the
/// account, its key or its bill, nor a sandbox paused until resumed.
pub(crate) fn is_provider_paused_text(why: &str) -> bool {
    let words = why.to_ascii_lowercase();
    !PAUSE_NEVER_SAID.iter().any(|w| words.contains(w)) && PROVIDER_PAUSE_SAID.iter().any(|w| words.contains(w))
}

/// Whether a plugin's error (its code, if it gave one, and its words)
/// says its provider is paused by its operator: the code
/// `provider_paused` (any case), or with no code, or one pill does not
/// know, words that say so ([`is_provider_paused_text`]). Never with words
/// that say it is for good, nor a code that says what else went wrong.
pub(crate) fn is_provider_paused(code: Option<&str>, why: &str) -> bool {
    let words = why.to_ascii_lowercase();
    if PAUSE_NEVER_SAID.iter().any(|w| words.contains(w)) {
        return false;
    }
    let Some(code) = code.map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()) else {
        return is_provider_paused_text(why);
    };
    if code == "provider_paused" {
        return true;
    }
    let other = PERMANENT_CODES.contains(&code.as_str())
        || NO_FAILOVER_CODES.contains(&code.as_str())
        || VM_CAPACITY_CODES.contains(&code.as_str())
        || BUSY_CODES.contains(&code.as_str())
        || code == "snapshot_expired"
        || code == "disabled";
    !other && is_provider_paused_text(why)
}

/// The program of an integrated provider: `pill-sandbox-<id before the dot>`.
pub fn integrated_program(id: &str) -> String {
    format!("pill-sandbox-{}", id.split('.').next().unwrap_or(id))
}

/// A program by its name, when one can be run: beside the hub's own
/// program first (where the desktop app and the release packages put its
/// sidecars, which need not be on any `PATH`), then on the hub's `PATH`.
/// `PILL_HUB_SANDBOX_BESIDE=off` skips the look beside the hub, so that
/// only the `PATH` decides.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let looks_beside = !std::env::var("PILL_HUB_SANDBOX_BESIDE").is_ok_and(|v| v.trim() == "off");
    if let Some(found) = looks_beside.then(|| beside_hub(name)).flatten() {
        return Some(found);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|dir| dir.is_absolute()).flat_map(|dir| with_suffix(&dir, name)).find(|p| runnable(p))
}

/// A program by its name in the hub's own program's folder.
fn beside_hub(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    with_suffix(dir, name).into_iter().find(|p| runnable(p))
}

/// `name` in `dir`, and on Windows `name.exe` too.
fn with_suffix(dir: &Path, name: &str) -> Vec<PathBuf> {
    let mut paths = vec![dir.join(name)];
    let suffix = std::env::consts::EXE_SUFFIX;
    if !suffix.is_empty() && !name.ends_with(suffix) {
        paths.push(dir.join(format!("{name}{suffix}")));
    }
    paths
}

/// Whether a file is there and may be run.
pub fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The integrated providers, each with what setting it up asks (its API
/// key, pasted and kept by the hub), whether its plugin is on the hub's
/// `PATH`, and how its key is verified: `live` (the plugin is asked with it)
/// when it is, `format` (its form alone, and live once the plugin is
/// installed) when not. Never "not on this hub": each can be set up now.
/// What `places.list` answers as `integrated_sandbox_providers`.
pub fn integrated() -> Vec<Value> {
    pill_proto::places::integrated_providers()
        .into_iter()
        .map(|(id, name, _)| {
            let program = integrated_program(id);
            let installed = on_path(&program).is_some();
            json!({
                "id": id,
                "name": name,
                "program": program,
                "installed": installed,
                "available": true,
                "setup": pill_proto::places::integrated_setup(id),
                "setup_url": pill_proto::places::integrated_setup_url(id),
                "verify": if installed { "live" } else { "format" },
                // Its sizes and GPUs, as its plugin says them: what a row of
                // it shows until its own plugin was read.
                "resources": pill_proto::places::integrated_resources(id),
            })
        })
        .collect()
}

/// The program a provider runs: an integrated one's found on `PATH`.
pub fn program_of(provider: &SandboxProvider) -> Result<PathBuf, String> {
    match provider.kind {
        SandboxKind::Integrated => {
            let program = integrated_program(&provider.plugin);
            on_path(&program).ok_or_else(|| format!("{program} is not installed on the hub's machine (it is not on the hub's PATH)"))
        }
        SandboxKind::Custom => Ok(PathBuf::from(&provider.plugin)),
    }
}

/// A sandbox's id as a plugin is given it: never one it could take for an
/// option, nor one that breaks a line.
pub fn sandbox_id(id: &str) -> Result<&str, String> {
    if id.is_empty() {
        return Err("name the sandbox: `sandbox`".into());
    }
    if id.starts_with('-') {
        return Err(format!("`{id}` is not a sandbox's id: it starts with `-`"));
    }
    if id.contains(['\0', '\n', '\r']) {
        return Err("a sandbox's id holds no line break or NUL".into());
    }
    Ok(id)
}

/// The environment a provider's kept secret is given in: whole, as
/// `PILL_SANDBOX_CREDENTIAL`, and under the one variable a plugin declares
/// (whole there too: a plugin reads a key, or its JSON, from either). A
/// secret kept as one JSON object of fields (a provider set up with more
/// than its key) gives a plugin that declares several each of them under
/// its own variable, by the field the integrated providers read from it
/// (`integrated_field_for_env`) or by the variable's own name.
pub fn secret_env(declared: &[String], value: &str) -> Vec<(String, String)> {
    let mut env = vec![(CREDENTIAL_VAR.to_owned(), value.to_owned())];
    let declared: Vec<&String> = declared.iter().filter(|d| d.as_str() != CREDENTIAL_VAR).collect();
    match (declared.as_slice(), packed_fields(value)) {
        ([only], _) => env.push(((*only).clone(), value.to_owned())),
        (several, Some(fields)) => {
            for var in several {
                let by_field = pill_proto::places::integrated_field_for_env(var).and_then(|f| fields.get(f.name).cloned());
                if let Some(v) = by_field.or_else(|| fields.get(var.as_str()).cloned()) {
                    env.push(((*var).clone(), v));
                }
            }
        }
        _ => {}
    }
    env
}

/// The environment `pill-hub plugin test` gives a plugin, from this
/// shell's (`lookup`), as the hub gives it a kept secret ([`secret_env`]):
/// `PILL_SANDBOX_CREDENTIAL` when the shell sets it, else made from the
/// variables it declares (one: that value; several: packed as JSON by the
/// fields the integrated providers read from them, or by the variables'
/// names); and each declared variable the shell sets, as it sets it.
pub fn plugin_test_env(declared: &[String], lookup: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let set: Vec<(String, String)> = declared.iter().filter(|n| n.as_str() != CREDENTIAL_VAR).filter_map(|n| lookup(n).map(|v| (n.clone(), v))).collect();
    let credential = lookup(CREDENTIAL_VAR).or_else(|| match set.as_slice() {
        [] => None,
        [(_, only)] if declared.len() == 1 => Some(only.clone()),
        several => {
            let packed: serde_json::Map<String, Value> = several
                .iter()
                .map(|(var, v)| (pill_proto::places::integrated_field_for_env(var).map(|f| f.name.to_owned()).unwrap_or_else(|| var.clone()), Value::String(v.clone())))
                .collect();
            Some(Value::Object(packed).to_string())
        }
    });
    let Some(credential) = credential else { return set };
    let mut env = secret_env(declared, &credential);
    for (var, v) in set {
        match env.iter_mut().find(|(name, _)| *name == var) {
            Some(given) => given.1 = v,
            None => env.push((var, v)),
        }
    }
    env
}

/// A secret kept as one JSON object of text fields, by name: None when it
/// is a plain key.
fn packed_fields(value: &str) -> Option<BTreeMap<String, String>> {
    let trimmed = value.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let map: serde_json::Map<String, Value> = serde_json::from_str(trimmed).ok()?;
    Some(map.into_iter().filter_map(|(k, v)| v.as_str().map(|v| (k, v.trim().to_owned()))).collect())
}

/// The field a variable gives a plugin when it is one a member may see (a
/// workspace, a region, an address): never hidden, nor read as a leak.
fn shown_field(var: &str) -> Option<pill_proto::places::IntegratedSetupField> {
    pill_proto::places::integrated_field_for_env(var).filter(|f| f.kind != pill_proto::places::SetupFieldKind::Secret)
}

/// Every value of a kept secret never to be shown: the whole of it, and,
/// kept as JSON fields, each field a member keeps secret (a key, or one no
/// integrated provider names), of 4 characters or more. A workspace, a
/// region or a base image is not hidden.
pub fn secret_values(value: &str) -> Vec<String> {
    let mut all = vec![value.to_owned()];
    if let Some(fields) = packed_fields(value) {
        all.extend(fields.into_iter().filter(|(k, v)| v.len() >= 4 && pill_proto::places::integrated_field_secret(k)).map(|(_, v)| v));
    }
    all
}

/// How a provider's key was verified when it was added or changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verified {
    /// Its plugin answered with it.
    Live,
    /// Its form alone: its plugin is not installed on the hub's machine yet.
    Format,
}

/// How long a whole probe of a plugin being attached may take.
pub const PROBE_WITHIN: Duration = Duration::from_secs(45);

/// A plugin's folder or program as a member gave it: a full path on the
/// hub's machine, with no `..`, that is there. Its real place, links
/// followed.
pub fn plugin_path(path: &str) -> Result<PathBuf, String> {
    let given = Path::new(path.trim());
    if path.trim().is_empty() {
        return Err("name the plugin's folder or program: `path`".into());
    }
    if !given.is_absolute() {
        return Err(format!("`{path}` is not a full path: name the plugin by its full path on the hub's machine"));
    }
    if given.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("`{path}` holds `..`: name the plugin's folder itself"));
    }
    given.canonicalize().map_err(|_| format!("there is nothing at {path} on the hub's machine"))
}

/// A program a manifest names, as it really is (links followed), only when
/// it is still inside the plugin's folder.
pub fn inside_folder(folder: &Path, program: &Path) -> Result<PathBuf, String> {
    let folder = folder.canonicalize().map_err(|err| format!("{}: {err}", folder.display()))?;
    let real = program.canonicalize().map_err(|_| format!("{} is not there: the manifest names a program the folder does not hold", program.display()))?;
    if !real.starts_with(&folder) {
        return Err(format!("{} leads outside the plugin's folder (to {}): a plugin's program is its own", program.display(), real.display()));
    }
    Ok(real)
}

/// A probe of a sandbox plugin: it describes itself in time, answers a
/// command it does not know with a JSON error, never prints its secret,
/// and with a key and a count, counts.
async fn probe(program: &Path, key: Option<&str>) -> (Vec<pill_proto::places::PluginCheck>, Option<Described>) {
    use pill_proto::places::PluginCheck;
    let mut checks = Vec::new();
    let mut push = |name: &str, ok: bool, detail: String| checks.push(PluginCheck { name: name.into(), ok, detail });
    let started = Instant::now();
    // Given none, it is watched for the key all the same: one read from
    // elsewhere never reaches the provider's name or this check's detail.
    let watch = key.map(secret_values).unwrap_or_default();
    let d = match describe_watching(program, &watch, DESCRIBE_AT_WORK).await {
        Ok(d) => {
            push("describe", true, format!("{} answered in {} ms", d.name, started.elapsed().as_millis()));
            d
        }
        Err(why) => {
            push("describe", false, why);
            return (checks, None);
        }
    };
    let env = key.map(|k| secret_env(&d.secrets, k)).unwrap_or_default();
    match call(program, &["pill-probe-unknown"], &env, DESCRIBE_AT_WORK).await {
        Ok(c) => {
            let ok = c.code != Some(0) && c.out["error"].is_object() && !c.leaked;
            push("errors", ok, if ok { "a command it does not know is answered with a JSON error".into() } else if c.leaked { "it printed its secret".into() } else { "a command it does not know was not answered with a JSON error on stdout and a failing exit".into() });
        }
        Err(why) => push("errors", false, why),
    }
    if let (Some(_), true) = (key, d.fields.active_count) {
        match call(program, &["count"], &env, CALL_WITHIN).await {
            Ok(c) if c.leaked => push("count", false, "it printed its secret".into()),
            Ok(c) => match answer(c, "count") {
                Ok(o) if o["active"].is_u64() => push("count", true, format!("{} active, with its key", o["active"])),
                Ok(_) => push("count", false, "no `active` number".into()),
                Err(why) => push("count", false, why),
            },
            Err(why) => push("count", false, why),
        }
    }
    let ok = checks.iter().all(|c| c.ok);
    (checks, ok.then_some(d))
}

/// Text with every secret in it redacted: the longest first, so one that
/// begins another never leaves the other's end showing.
pub(crate) fn redact(text: &str, hidden: &[&str]) -> String {
    let mut hidden: Vec<&str> = hidden.iter().copied().filter(|s| !s.is_empty()).collect();
    hidden.sort_by_key(|s| std::cmp::Reverse(s.len()));
    hidden.iter().fold(text.to_owned(), |text, secret| text.replace(secret, REDACTED))
}

/// `text`, a note on a job's sandbox or why it failed, as it is told: with
/// every secret of `hidden`, every link's key and a sandbox's own token cut
/// ([`pill_proto::link_tokens::redact_with`]).
fn told(text: &str, hidden: &[&str]) -> String {
    pill_proto::link_tokens::redact_with(text, hidden)
}

/// Redacts every secret in a JSON value's text and keys; true when one
/// was there.
fn scrub(value: &mut Value, hidden: &[&str]) -> bool {
    let holds = |text: &str| hidden.iter().any(|s| text.contains(s));
    match value {
        Value::String(text) if holds(text) => {
            *text = redact(text, hidden);
            true
        }
        Value::Array(list) => list.iter_mut().fold(false, |found, v| scrub(v, hidden) | found),
        Value::Object(map) => {
            let mut found = false;
            let old = std::mem::take(map);
            for (key, mut v) in old {
                found |= scrub(&mut v, hidden);
                let key = if holds(&key) {
                    found = true;
                    redact(&key, hidden)
                } else {
                    key
                };
                map.insert(key, v);
            }
            found
        }
        _ => false,
    }
}

/// A plugin's process group, killed when it is let go.
// Killed on Unix; on Windows nothing is held to kill.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) struct Group(Option<i32>);

impl Group {
    /// The process group a child was started in (`process_group(0)`):
    /// killed, every process in it, when this is dropped.
    pub(crate) fn of(pid: Option<u32>) -> Group {
        Group(pid.and_then(|pid| i32::try_from(pid).ok()))
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        if let Some(group) = self.0.take() {
            // SAFETY: killpg sends a signal and touches no memory; a group
            // already gone answers ESRCH, which is ignored.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Reads a stream to its end, keeping at most `most` bytes; true when there
/// was more.
async fn read_capped<R: tokio::io::AsyncRead + Unpin>(from: Option<R>, most: usize) -> (Vec<u8>, bool) {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    let mut over = false;
    let Some(mut from) = from else { return (kept, over) };
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match from.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let room = most.saturating_sub(kept.len());
                over |= n > room;
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
    (kept, over)
}

/// Runs one command of a plugin, given `secrets` (and the hub's baseline
/// environment alone).
pub async fn call(program: &Path, args: &[&str], secrets: &[(String, String)], within: Duration) -> Result<Called, String> {
    call_in(program, args, secrets, within, None).await
}

/// As [`call`], with what the plugin reads on its stdin (`exec` passes it
/// to the command it runs).
pub async fn call_in(program: &Path, args: &[&str], secrets: &[(String, String)], within: Duration, stdin: Option<Vec<u8>>) -> Result<Called, String> {
    call_env(program, args, secrets, &[], within, stdin).await
}

/// The environment that tells a plugin the time its call has (`within`,
/// [`TIMEOUT_VAR`]): a second at the least, as a plugin reads `0` as none.
fn timed(within: Duration) -> [(&'static str, String); 1] {
    [(TIMEOUT_VAR, within.as_secs().max(1).to_string())]
}

/// As [`call_in`], with more of the environment that is no secret (the
/// call's time, [`TIMEOUT_VAR`]): never redacted, never taken for a key.
pub async fn call_env(program: &Path, args: &[&str], secrets: &[(String, String)], plain: &[(&str, String)], within: Duration, stdin: Option<Vec<u8>>) -> Result<Called, String> {
    run_plugin(program, args, secrets, plain, &[], within, stdin).await
}

/// As [`call`], given no secret, and watching for `watch` all the same:
/// values the plugin is never given (the hub's kept secret, as `describe`
/// is run) but must never print either. One it prints anyway it read from
/// elsewhere: it is redacted and the call is `leaked`, as for a secret it
/// was given.
pub async fn call_watching(program: &Path, args: &[&str], watch: &[String], within: Duration) -> Result<Called, String> {
    run_plugin(program, args, &[], &[], watch, within, None).await
}

/// The values of a plugin's environment never to be shown: each secret's
/// ([`secret_values`]), but for a field a member may see (a workspace, a
/// region), given under an integrated provider's variable or, to a plugin
/// that declares several, under the field's own name (`url`,
/// `default_image`). `PILL_SANDBOX_CREDENTIAL` is neither: the whole secret
/// is always hidden.
pub fn hidden_values(secrets: &[(String, String)]) -> Vec<String> {
    let shown = |name: &str| shown_field(name).is_some() || !pill_proto::places::integrated_field_secret(name);
    secrets.iter().filter(|(name, _)| !shown(name)).flat_map(|(_, v)| secret_values(v)).collect()
}

/// `describe`, given no secret, watching for `watch`: what the plugin at
/// `program` says of itself. One that prints a watched value is refused
/// (its answer dropped, the value redacted from why).
pub async fn describe_watching(program: &Path, watch: &[String], within: Duration) -> Result<Described, String> {
    call_watching(program, &["describe"], watch, within).await.and_then(|c| answer(c, "describe")).and_then(|o| described(&o))
}

/// Runs one command of a plugin: [`call_env`]'s, given `secrets` and
/// `plain`, with `watch` looked for and redacted beside `secrets` but never
/// given.
async fn run_plugin(program: &Path, args: &[&str], secrets: &[(String, String)], plain: &[(&str, String)], watch: &[String], within: Duration, stdin: Option<Vec<u8>>) -> Result<Called, String> {
    let shown = program.display();
    let what = args.first().copied().unwrap_or("");
    let mut command = tokio::process::Command::new(program);
    let input = if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() };
    command.args(args).env_clear().stdin(input).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    for name in BASELINE {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for (name, value) in plain {
        command.env(name, value);
    }
    for (name, value) in secrets {
        command.env(name, value);
    }
    #[cfg(unix)]
    command.process_group(0);
    // A program just written can be busy for a moment, while another
    // thread's child still holds it open for writing until it execs.
    let mut tries = 0;
    let mut child = loop {
        match command.spawn() {
            Err(err) if err.raw_os_error() == Some(libc::ETXTBSY) && tries < 10 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            spawned => break spawned.map_err(|err| format!("{shown} could not be run: {err}"))?,
        }
    };
    let mut group = Group(child.id().and_then(|pid| i32::try_from(pid).ok()));
    // Written while its output is read, so neither waits on the other; a
    // plugin that stops reading ends the write, and the call goes on.
    if let (Some(bytes), Some(mut to)) = (stdin, child.stdin.take()) {
        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let _ = to.write_all(&bytes).await;
            let _ = to.shutdown().await;
        });
    }
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let reads = async { tokio::join!(read_capped(stdout, OUTPUT_MOST), read_capped(stderr, OUTPUT_MOST)) };
    tokio::pin!(reads);
    let deadline = tokio::time::sleep(within);
    tokio::pin!(deadline);
    let (mut status, mut got) = (None, None);
    let mut after: Option<std::pin::Pin<Box<tokio::time::Sleep>>> = None;
    while status.is_none() || got.is_none() {
        tokio::select! {
            exited = child.wait(), if status.is_none() => {
                status = Some(exited.map_err(|err| format!("{shown}: {err}"))?);
                after = Some(Box::pin(tokio::time::sleep(AFTER_EXIT)));
            }
            read = &mut reads, if got.is_none() => got = Some(read),
            // It exited, and what it started still holds its output open.
            _ = async { after.as_mut().expect("set").await }, if after.is_some() => {
                group.kill();
                after = None;
            }
            _ = &mut deadline => {
                group.kill();
                return Err(format!("{shown} {what} did not answer within {} s", within.as_secs()));
            }
        }
    }
    group.kill();
    let (status, ((out, out_over), (err, _))) = (status.expect("exited"), got.expect("read"));
    if out_over {
        return Err(format!("{shown} {what} printed more than {} MiB", OUTPUT_MOST / (1024 * 1024)));
    }
    let mut values = hidden_values(secrets);
    values.extend(watch.iter().cloned());
    let hidden: Vec<&str> = values.iter().map(String::as_str).filter(|v| v.len() >= 4).collect();
    let (stdout, stderr) = (String::from_utf8_lossy(&out), String::from_utf8_lossy(&err));
    let mut leaked = hidden.iter().any(|s| stdout.contains(s) || stderr.contains(s));
    let (stdout, stderr) = (redact(&stdout, &hidden), redact(&stderr, &hidden));
    let mut parsed = stdout.lines().rev().map(str::trim).find(|l| !l.is_empty()).and_then(|l| serde_json::from_str::<Value>(l).ok()).unwrap_or(Value::Null);
    // Written another way in JSON (`\u…`), it is a secret still.
    leaked |= scrub(&mut parsed, &hidden);
    Ok(Called { code: status.code(), out: parsed, stdout, stderr, leaked })
}

/// Why a call of a plugin did not give an answer: the plugin's own error
/// code where it said one, the words to show (secrets redacted), and
/// whether it is the plugin's process that failed rather than a structured
/// answer (it could not be run, did not answer in time or in JSON, or
/// exited saying no code).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginError {
    pub code: Option<String>,
    pub message: String,
    pub transport: bool,
    /// Its answer was dropped because it printed its secret back.
    pub leaked: bool,
}

/// Error codes that say what was asked is wrong, not the provider: the
/// one place a `create` never fails over. Any other code (out of capacity,
/// paused, unreachable, an HTTP 5xx, a sandbox that never started, a bad
/// answer, a missing, refused or revoked key, or a code pill does not know)
/// fails over, as a plugin's process failing does.
pub const NO_FAILOVER_CODES: &[&str] = &["invalid_input", "bad_args", "unsupported", "not_found"];

/// A job's size, GPU or base one provider could not give (its plugin refused
/// it, or takes no such option): the next provider in order is tried, and the
/// provider is not counted as failing.
pub const SIZE_REFUSED: &str = "size_refused";

/// A plugin's refusal of the base it was asked for (`--image`) as one the
/// next provider may have ([`SIZE_REFUSED`]): `unsupported`, or an
/// `invalid_input` whose words name the base or `--image`. An
/// `invalid_input` that names neither (a time to live, a project) is some
/// other fault of what was asked, and stays as it is. `image` is the base
/// asked for, none or `default` where none was.
fn base_refused(e: PluginError, image: Option<&str>) -> PluginError {
    let Some(image) = image.filter(|i| *i != pill_proto::sandbox_jobs::SANDBOX_IMAGE_DEFAULT) else { return e };
    let said = e.message.to_ascii_lowercase();
    let names_it = || said.contains("--image") || said.contains(&image.to_ascii_lowercase());
    match e.code.as_deref().map(|c| c.trim().to_ascii_lowercase()).as_deref() {
        Some("unsupported") => PluginError { code: Some(SIZE_REFUSED.into()), ..e },
        Some("invalid_input") if names_it() => PluginError { code: Some(SIZE_REFUSED.into()), ..e },
        _ => e,
    }
}

/// The base a `create`'s answer says its sandbox started from (`image`,
/// optional): a name on one line, or none.
fn image_said(out: &Value) -> Option<String> {
    out["image"].as_str().map(str::trim).filter(|i| !i.is_empty() && i.len() <= pill_proto::sandbox_jobs::SANDBOX_IMAGE_MOST && !i.chars().any(char::is_control)).map(str::to_owned)
}

impl PluginError {
    /// The plugin's process failed: it could not be run, timed out, or
    /// crashed without a structured answer.
    pub fn transport(message: String) -> PluginError {
        PluginError { code: None, message, transport: true, leaked: false }
    }

    /// Whether another provider may be tried instead. A `create` fails over
    /// by default: the hub builds its arguments, so whatever went wrong is
    /// the provider's (or its key's, as when its kept secret is missing
    /// before anything is run) and another may take the job. Never once
    /// the plugin printed its secret back, nor on a code that says what was
    /// asked is wrong ([`NO_FAILOVER_CODES`], in any case).
    pub fn failover_eligible(&self) -> bool {
        if self.leaked {
            return false;
        }
        let code = self.code.as_deref().map(str::trim).unwrap_or_default();
        !NO_FAILOVER_CODES.iter().any(|c| c.eq_ignore_ascii_case(code))
    }

    /// Its words with its code where the words do not say it already, as
    /// a failover line or a failed job says why.
    pub fn said(&self) -> String {
        match self.code.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            Some(code) if !self.message.contains(code) => format!("{code}: {}", self.message),
            _ => self.message.clone(),
        }
    }
}

impl std::fmt::Display for PluginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The answer of a call that worked, or the plugin's own error. An answer
/// that held a secret it was given is dropped.
fn answer(called: Called, what: &str) -> Result<Value, String> {
    answer_err(called, what).map_err(|e| e.message)
}

/// As [`answer`], keeping the plugin's error code and whether its process
/// failed rather than answering with an error.
pub(crate) fn answer_err(called: Called, what: &str) -> Result<Value, PluginError> {
    if called.code == Some(0) && called.out.is_object() {
        if called.leaked {
            return Err(PluginError { code: None, message: format!("{what}: the plugin printed its secret back: its answer was dropped"), transport: false, leaked: true });
        }
        return Ok(called.out);
    }
    let code = called.out["error"]["code"].as_str().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
    let said = called.out["error"]["message"].as_str().map(str::to_owned).or_else(|| code.clone());
    let message = match (said, called.code) {
        (Some(said), _) => format!("{what}: {said}"),
        (None, Some(0)) => format!("{what}: the plugin did not answer in JSON"),
        (None, Some(code)) => format!("{what}: the plugin exited {code}"),
        (None, None) => format!("{what}: the plugin was stopped"),
    };
    let transport = code.is_none();
    Err(PluginError { code, message, transport, leaked: false })
}

/// A `describe` answer, checked: API 1, a name, and only known fields.
pub fn described(out: &Value) -> Result<Described, String> {
    if out["api"].as_u64() != Some(1) {
        return Err("the plugin does not speak the Pill Sandbox Plugin API 1 (`api` is not 1)".into());
    }
    let name = out["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("the plugin gives no `name`")?.to_owned();
    let secrets = match &out["secrets"] {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().map(|s| s.as_str().map(str::to_owned).ok_or("`secrets` names environment variables, as text")).collect::<Result<_, _>>()?,
        _ => return Err("`secrets` is a list of names".into()),
    };
    if let Some(bad) = secrets.iter().find(|s| s.is_empty() || !s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
        return Err(format!("`{bad}` is not a name an environment variable can have"));
    }
    let fields = out["fields"].as_object().ok_or("the plugin gives no `fields`")?;
    if let Some(unknown) = fields.keys().find(|k| !SandboxFields::NAMES.contains(&k.as_str())) {
        return Err(format!("`{unknown}` is not one of the fields a provider reports ({})", SandboxFields::NAMES.join(", ")));
    }
    let fields: SandboxFields = serde_json::from_value(Value::Object(fields.clone())).map_err(|err| format!("`fields`: {err}"))?;
    let setup_url = match &out["setup_url"] {
        Value::Null => None,
        Value::String(url) => {
            pill_proto::places::check_setup_url(url.trim())?;
            Some(url.trim().to_owned())
        }
        _ => return Err("`setup_url` is an https:// address, as text".into()),
    };
    let tier = match &out["tier"] {
        Value::Null => None,
        tier => Some(serde_json::from_value::<pill_proto::PluginTier>(tier.clone()).map_err(|err| format!("`tier` is not a plan as plugins say one (id, label, source, available, unavailable): {err}"))?),
    };
    // Optional: the options of `create` it takes. Ones pill does not know
    // are left out, never passed.
    let create: Vec<String> = match &out["create"] {
        Value::Null => Vec::new(),
        Value::Array(list) => list.iter().filter_map(Value::as_str).filter(|o| CREATE_OPTIONS.contains(o)).map(str::to_owned).collect(),
        _ => return Err("`create` is a list of the options `create` takes (project, ttl, from, inbound, isolated, size, vcpu, ram_gb, gpu, os, job, ephemeral)".into()),
    };
    // v1.1, beside `fields` so a v1 hub never refuses it: what its sandboxes
    // can do for threads. A v1 plugin says nothing, and runs jobs alone.
    let said = match &out["capabilities"] {
        Value::Null => serde_json::Map::new(),
        Value::Object(map) => map.clone(),
        _ => return Err("`capabilities` is an object of what its sandboxes can do (endpoint, resume)".into()),
    };
    let flag = |name: &str| -> Result<bool, String> {
        match said.get(name) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(format!("`capabilities.{name}` is true or false")),
        }
    };
    // Its own most closed inbound mode, when it names one: passed as
    // `create --inbound` for a sandbox that runs for anyone not the owner.
    // Left out, none is passed and the provider's default holds.
    let closed_inbound = match said.get("closed_inbound") {
        None | Some(Value::Null) => None,
        Some(Value::String(mode)) => {
            pill_proto::places::check_inbound_mode(mode).map_err(|why| format!("`capabilities.closed_inbound`: {why}"))?;
            if !create.iter().any(|o| o == "inbound") {
                return Err("`capabilities.closed_inbound` needs `inbound` in `create`".into());
            }
            Some(mode.clone())
        }
        Some(_) => return Err("`capabilities.closed_inbound` is the provider's most closed inbound mode, as text".into()),
    };
    let capabilities = SandboxCapabilities { endpoint: flag("endpoint")?, resume: flag("resume")?, isolated: create.iter().any(|o| o == "isolated"), closed_inbound, endpoint_revoke: flag("endpoint_revoke")? };
    let binds_all = flag("bind_all_interfaces")?;
    // v1.2, beside `fields` too: its sizes and GPUs. Left out by an older
    // plugin: none, and a job asks no size of it.
    let resources = match &out["resources"] {
        Value::Null => SandboxResources::default(),
        said @ Value::Object(_) => serde_json::from_value::<SandboxResources>(said.clone()).map_err(|err| format!("`resources` is its sizes, ceilings, GPUs, Macs and templates (sizes, max_vcpu, max_ram_gb, default_vcpu, default_ram_gb, gpus, macos, templates): {err}"))?.sanitized(),
        _ => return Err("`resources` is an object of its sizes, ceilings, GPUs and Macs".into()),
    };
    Ok(Described { name, secrets, fields, setup_url, tier, create, capabilities, resources, binds_all })
}

/// How long `warm save` may take, as the spec has it.
pub const WARM_SAVE_WITHIN: Duration = Duration::from_secs(600);

/// One warm base as `warm list` or `warm save` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct WarmBase {
    pub name: String,
    pub id: Option<String>,
    pub gb: Option<f64>,
    pub saved_at: Option<i64>,
    /// `ready`, `saving` or `failed`; left out, it is ready.
    pub state: Option<String>,
}

impl WarmBase {
    fn of(item: &Value) -> Option<WarmBase> {
        let name = item["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?.to_owned();
        let text = |key: &str| item[key].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
        Some(WarmBase { name, id: text("id"), gb: item["gb"].as_f64(), saved_at: item["saved_at"].as_i64(), state: text("state") })
    }

    /// Only a ready base can be booted from.
    pub fn ready(&self) -> bool {
        self.state.as_deref().is_none_or(|s| s.eq_ignore_ascii_case("ready"))
    }

    pub fn saving(&self) -> bool {
        self.state.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("saving"))
    }
}

/// Whether `name` is one a warm base may be saved under here: 1 to 63
/// letters, digits, `.`, `_` or `-`, never starting with `-`.
pub fn check_base_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty() && name.len() <= 63 && !name.starts_with('-') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(format!("`{name}` is not a warm base's name: 1 to 63 letters, digits, `.`, `_` or `-`"))
    }
}

/// What `resume` said became of a stopped sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResumeOutcome {
    Running,
    /// Still waking when the call's time ran out: `status` says when it runs.
    Starting,
    /// The provider let its snapshot go: a fresh sandbox is made instead.
    SnapshotExpired,
    NotFound,
    /// The provider has no room for another VM now ([`resume_no_room`],
    /// [`NoRoom::Capacity`]): the sandbox is still there, asleep, and wakes
    /// once room is made, as by putting another idle one to sleep. Its
    /// words, as the plugin said them (secrets redacted).
    CapacityExhausted(String),
    /// The provider is rate limited or overloaded for now
    /// ([`NoRoom::Busy`]): the sandbox is still there, asleep, and wakes
    /// with a later try. Stopping another VM does not lift it.
    Busy(String),
    /// The provider as a whole is paused by its operator
    /// ([`is_provider_paused`]): the sandbox is still there, asleep, and
    /// wakes once the provider is unpaused. Its words, secrets redacted.
    ProviderPaused(String),
}

/// What `stop` (or `kill`) said became of a sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// Stopped: the state its provider said (`stopped` when it said none).
    Stopped(String),
    /// Its provider has no such sandbox (`not_found`): already gone, so
    /// nothing is left to stop. Its words, secrets redacted.
    NotFound(String),
}

/// Whether a plugin's error code says the sandbox is gone (`not_found`),
/// however it is cased or padded.
fn is_not_found(code: &str) -> bool {
    code.trim().eq_ignore_ascii_case("not_found")
}

/// What a `stop` call's answer, or its error's code and words, mean.
fn stop_outcome(coded: Result<Value, (Option<String>, String)>) -> Result<StopOutcome, String> {
    match coded {
        Ok(out) => Ok(StopOutcome::Stopped(out["state"].as_str().unwrap_or("stopped").to_owned())),
        Err((Some(code), why)) if is_not_found(&code) => Ok(StopOutcome::NotFound(redact_token(&why))),
        Err((_, why)) => Err(redact_token(&why)),
    }
}

/// The code a plugin gives a `resume` when the sandbox's stop, under way,
/// outlasted the call: it wakes once stopped.
const STOPPING_CODE: &str = "sandbox_stopping";

/// What a `resume` call's answer, or its error's code and words, mean. A
/// failure is said in its words alone, but one coded [`STOPPING_CODE`]
/// keeps its code before them when they lack it (E2B's, Blaxel's and
/// Morph's do): whether it passes is read from what is said
/// (`runner::recovery`'s `is_transient_sandbox_start_error`,
/// [`crate::sandbox_links::transfer_wake_passes`]).
pub(crate) fn resume_outcome(coded: Result<Value, (Option<String>, String)>) -> Result<ResumeOutcome, String> {
    match coded {
        Ok(out) => Ok(match out["state"].as_str() {
            Some("running") => ResumeOutcome::Running,
            _ => ResumeOutcome::Starting,
        }),
        Err((Some(code), _)) if code == "snapshot_expired" => Ok(ResumeOutcome::SnapshotExpired),
        Err((Some(code), _)) if is_not_found(&code) => Ok(ResumeOutcome::NotFound),
        Err((code, why)) if is_provider_paused(code.as_deref(), &why) => Ok(ResumeOutcome::ProviderPaused(redact_token(&why))),
        Err((code, why)) => match resume_no_room(code.as_deref(), &why) {
            Some(NoRoom::Capacity) => Ok(ResumeOutcome::CapacityExhausted(redact_token(&why))),
            Some(NoRoom::Busy) => Ok(ResumeOutcome::Busy(redact_token(&why))),
            None => {
                let why = redact_token(&why);
                let stopping = code.is_some_and(|code| code.trim().eq_ignore_ascii_case(STOPPING_CODE));
                Err(if stopping && !why.to_ascii_lowercase().contains(STOPPING_CODE) { format!("{STOPPING_CODE}: {why}") } else { why })
            }
        },
    }
}

/// Error codes a plugin gives when it has no room for another VM now:
/// what is asked works once another of its VMs stops.
pub const VM_CAPACITY_CODES: &[&str] = &["capacity_exhausted", "capacity", "no_capacity", "insufficient_capacity", "no_ready_machine"];

/// Error codes a plugin gives when it is rate limited or overloaded for
/// now: what is asked may work later, whatever else stops.
pub const BUSY_CODES: &[&str] = &["rate_limited", "busy", "overloaded"];

/// Why a provider could not do what was asked now, though it may later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoRoom {
    /// No room for another VM: one stopping makes room.
    Capacity,
    /// Rate limited or overloaded: no VM stopping helps.
    Busy,
}

/// Whether a failed `resume` says the provider has no room now, and which
/// kind ([`NoRoom`]). By its code first: a VM capacity code
/// ([`VM_CAPACITY_CODES`]) or a busy one ([`BUSY_CODES`]), in any case; a
/// code that says what was asked is wrong ([`NO_FAILOVER_CODES`]) or that
/// the snapshot is gone is never. With no code or one pill does not know,
/// words that name VM capacity (`max concurrent VMs`, an `active budget`
/// spent, `capacity exhausted`, `at capacity`) are [`NoRoom::Capacity`];
/// an HTTP 503 alone is only with no code at all (a plugin that gives a
/// code of its own for a 503, as `http_503`, says a gateway's passing
/// trouble, not a full provider).
pub fn resume_no_room(code: Option<&str>, why: &str) -> Option<NoRoom> {
    let known = code.map(|c| c.trim().to_ascii_lowercase());
    let code = known.as_deref().unwrap_or_default();
    if VM_CAPACITY_CODES.contains(&code) {
        return Some(NoRoom::Capacity);
    }
    if BUSY_CODES.contains(&code) {
        return Some(NoRoom::Busy);
    }
    if NO_FAILOVER_CODES.contains(&code) || code == "snapshot_expired" {
        return None;
    }
    let words = why.to_ascii_lowercase();
    let phrases = ["max concurrent vms", "maximum concurrent vms", "active budget", "capacity exhausted", "capacity_exhausted", "out of capacity", "at capacity"];
    if phrases.iter().any(|p| words.contains(p)) {
        return Some(NoRoom::Capacity);
    }
    // A 503 said as HTTP's, with no code: the number alone, beside words
    // that make it a status (never part of an id or a longer number).
    let said_503 = words.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == "503");
    let status = ["http", "status", "unavailable"].iter().any(|w| words.contains(w));
    (known.is_none() && said_503 && status).then_some(NoRoom::Capacity)
}

/// What a thread's sandbox is made with (`create`, v1.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadSandbox {
    /// The base it starts from; the provider's default when left out.
    pub image: Option<String>,
    pub thread: String,
    pub project: Option<String>,
    /// A warm base, by its name or id.
    pub from: Option<String>,
    /// Who may connect to it from outside (`open`, `boat-only`).
    pub inbound: Option<String>,
    /// None of the provider account's environment in it.
    pub isolated: bool,
    /// How long it may live, where the plugin takes `--ttl`: a sandbox
    /// the hub makes for a moment (a warm base's staging), never a thread's.
    pub ttl: Option<u64>,
}

/// How long `create` of a thread's sandbox may take, and `resume`; the
/// plugin is told each ([`TIMEOUT_VAR`]).
pub const THREAD_CREATE_WITHIN: Duration = Duration::from_secs(180);
pub const RESUME_WITHIN: Duration = Duration::from_secs(120);

/// `create`'s arguments for a thread's sandbox: only the options its plugin
/// takes. Isolation and an inbound mode asked of a plugin that cannot keep
/// them are refused, never left out: a sandbox for someone who is not the
/// owner is never made open. Never `--ephemeral`: a thread's sandbox is
/// slept and resumed, and a warm base's staging is saved.
pub fn thread_create_args(asked: &ThreadSandbox, takes: &[String]) -> Result<Vec<String>, String> {
    let takes = |o: &str| takes.iter().any(|t| t == o);
    let mut args: Vec<String> = vec!["create".into(), "--image".into(), asked.image.clone().unwrap_or_else(|| "default".into()), "--thread".into(), asked.thread.clone()];
    if let Some(project) = asked.project.as_ref().filter(|_| takes("project")) {
        args.extend(["--project".into(), project.clone()]);
    }
    if let Some(ttl) = asked.ttl.filter(|_| takes("ttl")) {
        args.extend(["--ttl".into(), ttl.to_string()]);
    }
    if let Some(from) = &asked.from {
        if !takes("from") {
            return Err("its plugin cannot start a sandbox from a warm base (`create --from`)".into());
        }
        args.extend(["--from".into(), from.clone()]);
    }
    if let Some(inbound) = &asked.inbound {
        if !takes("inbound") {
            return Err(format!("its plugin cannot keep a sandbox's inbound connections to `{inbound}` (`create --inbound`)"));
        }
        args.extend(["--inbound".into(), inbound.clone()]);
    }
    if asked.isolated {
        if !takes("isolated") {
            return Err("its plugin cannot make a sandbox isolated from its account (`create --isolated`)".into());
        }
        args.push("--isolated".into());
    }
    Ok(args)
}

/// An error with any URL key in it hidden: `_token=` and what follows, in
/// any letter case, written plain or percent-encoded.
pub fn redact_token(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let rest = &lower[at..];
        let found = ["_token=", "%5ftoken%3d", "_token%3d", "%5ftoken="].iter().filter_map(|k| rest.find(k).map(|i| (i, k.len()))).min();
        let Some((i, len)) = found else {
            out.push_str(&text[at..]);
            break;
        };
        out.push_str(&text[at..at + i + len]);
        out.push_str(REDACTED);
        let value_from = at + i + len;
        let value_len = text[value_from..].find(|c: char| c == '&' || c == '#' || c == '"' || c == '\'' || c.is_whitespace()).unwrap_or(text.len() - value_from);
        at = value_from + value_len;
    }
    out
}

/// A call's answer, or its error's code (when it gave one: an empty or
/// blank one is none, as [`plugin_error_code`] has it) and words.
fn coded(called: Called, what: &str) -> Result<Value, (Option<String>, String)> {
    let code = called.out["error"]["code"].as_str().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
    answer(called, what).map_err(|why| (code, why))
}

impl Sandboxes {
    pub fn new(keys: Arc<Keys>) -> Sandboxes {
        Sandboxes { keys, described: Mutex::default(), lists: Mutex::default(), pushes: crate::sandbox_bin::PushLimiter::default(), paused: Mutex::default(), unpaused: tokio::sync::watch::Sender::new(HashMap::new()), pause_ttl: PROVIDER_PAUSE_TTL }
    }

    /// Why a provider is taken as paused by its operator now, when it was
    /// seen so within [`PROVIDER_PAUSE_TTL`]; one seen longer ago is let go.
    pub(crate) fn provider_paused_reason(&self, provider_id: &SandboxProviderId) -> Option<String> {
        self.provider_paused_reason_at(provider_id, Instant::now())
    }

    /// [`Sandboxes::provider_paused_reason`], as at `now`.
    fn provider_paused_reason_at(&self, provider_id: &SandboxProviderId, now: Instant) -> Option<String> {
        self.provider_pause_seen_at(provider_id, now).map(|(reason, _)| reason)
    }

    /// [`Sandboxes::provider_paused_reason`], with its sighting: a job
    /// passes the provider over by it, never for good.
    pub(crate) fn provider_pause_seen(&self, provider_id: &SandboxProviderId) -> Option<(String, PauseSeen)> {
        self.provider_pause_seen_at(provider_id, Instant::now())
    }

    fn provider_pause_seen_at(&self, provider_id: &SandboxProviderId, now: Instant) -> Option<(String, PauseSeen)> {
        let mut paused = self.paused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        paused.retain(|_, p| now.saturating_duration_since(p.at) < self.pause_ttl);
        paused.get(provider_id).map(|p| (p.reason.clone(), PauseSeen { until: p.at + self.pause_ttl, unpaused: self.provider_unpaused(provider_id) }))
    }

    /// Notes a provider seen paused by its operator now, for why (its
    /// words, URL keys redacted: hide any other secret in them first); the
    /// sighting noted.
    pub(crate) fn note_provider_paused(&self, provider_id: &SandboxProviderId, why: &str) -> PauseSeen {
        self.note_provider_paused_at(provider_id, why, Instant::now())
    }

    /// [`Sandboxes::note_provider_paused`], as at `at`.
    pub(crate) fn note_provider_paused_at(&self, provider_id: &SandboxProviderId, why: &str, at: Instant) -> PauseSeen {
        let reason = redact_token(why);
        let mut paused = self.paused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        paused.insert(provider_id.clone(), ProviderPause { reason, at });
        PauseSeen { until: at + self.pause_ttl, unpaused: self.provider_unpaused(provider_id) }
    }

    /// Forgets that a provider was seen paused: it answered as one that is
    /// not, or it is gone. Whoever holds a sighting of it is told.
    pub(crate) fn clear_provider_paused(&self, provider_id: &str) {
        let mut paused = self.paused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        paused.retain(|id, _| id.as_str() != provider_id);
        self.unpaused.send_modify(|said| *said.entry(provider_id.to_owned()).or_default() += 1);
    }

    /// How often a provider was said not to be paused so far.
    pub(crate) fn provider_unpaused(&self, provider_id: &SandboxProviderId) -> u64 {
        self.unpaused.borrow().get(provider_id.as_str()).copied().unwrap_or(0)
    }

    /// Told whenever some provider is said not to be paused.
    pub(crate) fn unpauses(&self) -> tokio::sync::watch::Receiver<HashMap<String, u64>> {
        self.unpaused.subscribe()
    }

    /// How long a sighting of a pause is kept.
    pub(crate) fn pause_ttl(&self) -> Duration {
        self.pause_ttl
    }

    /// Tests alone: sightings of a pause kept for `ttl`.
    #[cfg(test)]
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn with_pause_ttl(self, ttl: Duration) -> Sandboxes {
        Sandboxes { pause_ttl: ttl, ..self }
    }

    /// The bound on pushes of `pill-node` into each provider's sandboxes
    /// at once ([`crate::sandbox_bin::MAX_CONCURRENT_PUSHES_PER_PROVIDER`]).
    pub fn push_limiter(&self) -> &crate::sandbox_bin::PushLimiter {
        &self.pushes
    }

    /// Whether the kept secret `credential` names is there. Refused when
    /// it is not.
    fn kept(&self, credential: Option<&str>) -> Result<(), String> {
        if let Some(name) = credential.map(str::trim).filter(|c| !c.is_empty()) {
            if self.keys.secret(name).is_none() {
                return Err(format!("no secret is kept under `{name}`: keep it in Settings → Vault"));
            }
        }
        Ok(())
    }

    /// Whether an integrated provider can be added (or its key changed):
    /// its key is kept and has a key's form; where its plugin is on the
    /// hub's `PATH`, the plugin is asked with the key (`describe`, then its
    /// count) and must answer. A provider whose plugin is not installed yet
    /// is added on its key's form alone: it is checked live once it is. An
    /// id that is not an integrated provider's is left to the record, which
    /// names those that are.
    pub async fn integrated_ready(&self, id: &str, credential: Option<&str>) -> Result<Verified, String> {
        let Some((_, name, fields)) = pill_proto::places::integrated_providers().into_iter().find(|(known, _, _)| *known == id) else {
            return Ok(Verified::Format);
        };
        let Some(credential) = credential.map(str::trim).filter(|c| !c.is_empty()) else {
            return Err(format!("paste {name}'s API key (or name the kept secret it is under: `credential`)"));
        };
        self.kept(Some(credential))?;
        let (value, _) = self.keys.secret(credential).ok_or_else(|| format!("no secret is kept under `{credential}`"))?;
        pill_proto::places::integrated_key_ok(id, &value)?;
        let program = integrated_program(id);
        let Some(path) = on_path(&program) else { return Ok(Verified::Format) };
        let described = match describe_watching(&path, &secret_values(&value), DESCRIBE_AT_WORK).await {
            Ok(d) => d,
            Err(why) => return Err(format!("{name}'s plugin ({program}) did not describe itself: {why}")),
        };
        if fields.active_count {
            let env = secret_env(&described.secrets, &value);
            match call(&path, &["count"], &env, CALL_WITHIN).await.and_then(|c| answer(c, "count")) {
                Ok(o) if o["active"].is_u64() => {}
                Ok(_) => return Err(format!("{name} answered with no count of its sandboxes: is the key right?")),
                Err(why) => return Err(format!("{name} refused the key: {why}")),
            }
        }
        Ok(Verified::Live)
    }

    /// A custom provider's new key, tried: the plugin describes itself and,
    /// where it counts its sandboxes, counts them with it.
    pub async fn custom_ready(&self, program: &str, credential: Option<&str>) -> Result<(), String> {
        let described = self.describe(program, credential).await?;
        let Some(name) = credential.map(str::trim).filter(|c| !c.is_empty()) else { return Ok(()) };
        let (value, _) = self.keys.secret(name).ok_or_else(|| format!("no secret is kept under `{name}`"))?;
        if described.fields.active_count {
            let env = secret_env(&described.secrets, &value);
            call(Path::new(program), &["count"], &env, CALL_WITHIN).await.and_then(|c| answer(c, "count")).map_err(|why| format!("{} refused the key: {why}", described.name))?;
        }
        Ok(())
    }

    /// Checks a cloud sandbox plugin a member built before it is attached:
    /// where it is, its manifest when it comes as a folder, its program, its
    /// kept secret, and a probe of it (it describes itself, answers what it
    /// does not know with a JSON error, and with a key, counts). Bounded by
    /// [`PROBE_WITHIN`]. With every check passed, the program and what it
    /// said of itself.
    pub async fn validate(&self, path: &str, credential: Option<&str>) -> (pill_proto::places::PluginValidation, Option<(PathBuf, Described)>) {
        use pill_proto::places::{PluginAttachKind, PluginCheck, PluginValidation, SandboxPluginManifest};
        let mut v = PluginValidation { kind: Some(PluginAttachKind::Sandbox), path: path.to_owned(), ..PluginValidation::default() };
        let check = |v: &mut PluginValidation, name: &str, ok: bool, detail: String| v.checks.push(PluginCheck { name: name.into(), ok, detail });
        let finish = |mut v: PluginValidation, found: Option<(PathBuf, Described)>| {
            v.ok = !v.checks.is_empty() && v.checks.iter().all(|c| c.ok) && found.is_some();
            v.summary = match v.failed().first() {
                None if v.ok => format!("{} can be attached", v.name.clone().unwrap_or_else(|| "the plugin".into())),
                None => "the plugin was not checked whole".into(),
                Some(c) => format!("{}: {}", c.name, c.detail),
            };
            let ok = v.ok;
            (v, if ok { found } else { None })
        };
        let place = match plugin_path(path) {
            Ok(place) => place,
            Err(why) => {
                check(&mut v, "path", false, why);
                return finish(v, None);
            }
        };
        let mut manifest: Option<SandboxPluginManifest> = None;
        let program = if place.is_dir() {
            let file = place.join(pill_plugin::manifest::FILE);
            let read = std::fs::read_to_string(&file).map_err(|err| format!("no {} in the folder: {err}", pill_plugin::manifest::FILE));
            let parsed = read.and_then(|text| serde_json::from_str::<SandboxPluginManifest>(&text).map_err(|err| format!("{} is not a sandbox plugin's manifest: {err}", pill_plugin::manifest::FILE)));
            let m = match parsed {
                Ok(m) => m,
                Err(why) => {
                    check(&mut v, "manifest", false, why);
                    return finish(v, None);
                }
            };
            let mut wrong = m.check();
            // A plugin attached by hand never takes pill's own id.
            if pill_proto::integrations_exec::is_reserved_built_in_id(&m.id) {
                wrong.push(pill_proto::integrations_exec::reserved_id_refused());
            }
            check(&mut v, "manifest", wrong.is_empty(), if wrong.is_empty() { format!("{} {} ({})", m.name, m.version, m.id) } else { wrong.join("; ") });
            (v.id, v.name, v.version, v.secrets) = (Some(m.id.clone()), Some(m.name.clone()), Some(m.version.clone()), m.secrets.clone());
            // A manifest that is wrong stops here: its program is never run.
            if !wrong.is_empty() {
                return finish(v, None);
            }
            let inside = pill_proto::places::program_in(&place, &m.run.command).and_then(|p| inside_folder(&place, &p));
            manifest = Some(m);
            match inside {
                Ok(p) => p,
                Err(why) => {
                    check(&mut v, "program", false, why);
                    return finish(v, None);
                }
            }
        } else {
            check(&mut v, "manifest", true, "none: a program given alone says what it is by `describe`".into());
            place.clone()
        };
        if !runnable(&program) {
            check(&mut v, "program", false, format!("{} cannot be run: it is missing, or not a file, or not executable (chmod +x)", program.display()));
            return finish(v, None);
        }
        check(&mut v, "program", true, program.display().to_string());
        if let Err(why) = self.kept(credential) {
            check(&mut v, "secret", false, why);
            return finish(v, None);
        }
        let value = credential.map(str::trim).filter(|c| !c.is_empty()).and_then(|name| self.keys.secret(name)).map(|(value, _)| value);
        let probed = tokio::time::timeout(PROBE_WITHIN, probe(&program, value.as_deref())).await;
        let (checks, described) = match probed {
            Ok(got) => got,
            Err(_) => (vec![PluginCheck { name: "probe".into(), ok: false, detail: format!("it did not finish within {} s", PROBE_WITHIN.as_secs()) }], None),
        };
        v.checks.extend(checks);
        let Some(d) = described else { return finish(v, None) };
        if let Some(m) = &manifest {
            for s in &d.secrets {
                if !v.secrets.contains(s) {
                    v.secrets.push(s.clone());
                }
            }
            if m.name.trim() != d.name {
                v.checks.push(PluginCheck { name: "name".into(), ok: true, detail: format!("its manifest says {} and `describe` says {}: the manifest's is used", m.name, d.name) });
            }
        } else {
            (v.name, v.secrets) = (Some(d.name.clone()), d.secrets.clone());
        }
        let name = v.name.clone().unwrap_or_else(|| d.name.clone());
        // The manifest's setup page wins over what `describe` says.
        let setup_url = manifest.as_ref().and_then(|m| m.setup_url.clone()).or(d.setup_url.clone());
        finish(v, Some((program, Described { name, setup_url, ..d })))
    }

    /// What a plugin at `path` says of itself, given the kept secret
    /// `credential` names. Refused when that secret is not kept, and when
    /// there is no program there to run.
    pub async fn describe(&self, path: &str, credential: Option<&str>) -> Result<Described, String> {
        if path.is_empty() {
            return Err("name the plugin's program: `plugin`".into());
        }
        let program = PathBuf::from(path);
        if !program.is_absolute() {
            return Err("name the plugin by its full path".into());
        }
        if !program.is_file() {
            return Err(format!("there is no plugin at {path} on the hub's machine"));
        }
        if !runnable(&program) {
            return Err(format!("{path} cannot be run: make it executable (chmod +x)"));
        }
        self.kept(credential)?;
        self.describe_at(&program, &self.watched(credential), DESCRIBE_AT_WORK).await
    }

    /// What a provider's plugin says of itself now (`describe`, given no
    /// secret), an integrated one's found as any call of it is. Kept in
    /// this `Sandboxes`' own cache (the one places, threads' sandboxes and
    /// warm bases read), so an upgraded plugin's `create` options and
    /// secrets are followed there from its next call; another `Sandboxes`
    /// (the jobs') keeps what it read until it reads again. Refused, and
    /// nothing forgotten, when it cannot be run or does not describe itself.
    pub async fn describe_provider(&self, provider: &SandboxProvider) -> Result<Described, String> {
        let program = program_of(provider)?;
        if !program.is_absolute() {
            return Err(format!("{} is not named by its full path", program.display()));
        }
        if !program.is_file() {
            return Err(format!("there is no plugin at {} on the hub's machine", program.display()));
        }
        if !runnable(&program) {
            return Err(format!("{} cannot be run", program.display()));
        }
        self.describe_at(&program, &self.watched(provider.credential.as_deref()), DESCRIBE_AT_WORK).await
    }

    /// Every value of the kept secret `credential` names that is never to
    /// be shown ([`secret_values`]): none when it names none, or none kept.
    fn watched(&self, credential: Option<&str>) -> Vec<String> {
        credential.map(str::trim).filter(|c| !c.is_empty()).and_then(|name| self.keys.secret(name)).map(|(value, _)| secret_values(&value)).unwrap_or_default()
    }

    /// `describe`, given no secret but watched for `watch` (the provider's
    /// kept secret), within `timeout`: what the plugin at `program` says of
    /// itself, kept as what it is known by. One that prints a watched value
    /// is refused, and nothing of it kept.
    async fn describe_at(&self, program: &Path, watch: &[String], timeout: Duration) -> Result<Described, String> {
        let got = describe_watching(program, watch, timeout).await?;
        self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(program.to_path_buf(), got.clone());
        Ok(got)
    }

    /// The program a provider runs, and the environment it is run with:
    /// its kept secret, as [`secret_env`] gives it.
    async fn env(&self, provider: &SandboxProvider) -> Result<(PathBuf, Vec<(String, String)>), String> {
        let program = program_of(provider)?;
        let Some(name) = provider.credential.as_deref().filter(|c| !c.is_empty()) else { return Ok((program, Vec::new())) };
        let (value, _) = self.keys.secret(name).ok_or_else(|| format!("no secret is kept under `{name}`"))?;
        let known = self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&program).cloned();
        let declared = match known {
            Some(d) => d.secrets,
            None => match describe_watching(&program, &secret_values(&value), DESCRIBE_AT_WORK).await {
                Ok(d) => {
                    self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(program.clone(), d.clone());
                    d.secrets
                }
                Err(_) => Vec::new(),
            },
        };
        Ok((program, secret_env(&declared, &value)))
    }

    /// The program a provider's job runs through, its environment, as any
    /// call of it is given, and the optional options its `create` takes.
    pub(crate) async fn job_env(&self, provider: &SandboxProvider) -> Result<(PathBuf, Vec<(String, String)>, Vec<String>), String> {
        let (program, env) = self.env(provider).await?;
        let known = self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&program).cloned();
        let create = match known {
            Some(d) => d.create,
            None => match describe_watching(&program, &self.watched(provider.credential.as_deref()), DESCRIBE_AT_WORK).await {
                Ok(d) => {
                    self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(program.clone(), d.clone());
                    d.create
                }
                Err(_) => Vec::new(),
            },
        };
        Ok((program, env, create))
    }

    /// As [`Sandboxes::job_env`], for a thread's sandbox: what `create`
    /// takes must be known, so a `describe` that fails now is an error,
    /// never read as a plugin that takes nothing.
    async fn thread_env(&self, provider: &SandboxProvider) -> Result<(PathBuf, Vec<(String, String)>, Vec<String>), String> {
        let (program, env) = self.env(provider).await?;
        let known = self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&program).cloned();
        let create = match known {
            Some(d) => d.create,
            None => {
                let d = describe_watching(&program, &self.watched(provider.credential.as_deref()), DESCRIBE_AT_WORK).await.map_err(|why| format!("{} could not say what it takes: {why}", provider.name))?;
                self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(program.clone(), d.clone());
                d.create
            }
        };
        Ok((program, env, create))
    }

    /// Whether `create` boots a provider's sandboxes from a warm base
    /// (`create --from`), as its `describe` says now.
    pub async fn takes_from(&self, provider: &SandboxProvider) -> bool {
        self.thread_env(provider).await.is_ok_and(|(_, _, takes)| takes.iter().any(|t| t == "from"))
    }

    /// A provider's warm bases (`warm list`), followed through its pages.
    pub async fn warm_list(&self, provider: &SandboxProvider) -> Result<Vec<WarmBase>, String> {
        if !provider.fields.warm_bases {
            return Err(format!("{} keeps no warm bases", provider.name));
        }
        Ok(self.all(provider, true).await?.iter().filter_map(WarmBase::of).collect())
    }

    /// Saves a sandbox as the warm base `name` (`warm save`): answered once
    /// the base is ready. The plugin is told its time.
    pub async fn warm_save(&self, provider: &SandboxProvider, name: &str, sandbox: &str) -> Result<WarmBase, String> {
        check_base_name(name)?;
        let sandbox = sandbox_id(sandbox)?;
        let (program, env) = self.env(provider).await?;
        let within = WARM_SAVE_WITHIN;
        let called = call_env(&program, &["warm", "save", "--name", name, "--", sandbox], &env, &[(TIMEOUT_VAR, within.as_secs().to_string())], within + Duration::from_secs(10), None)
            .await
            .map_err(|why| redact_token(&why))?;
        self.forget_lists(provider);
        let out = answer(called, "warm save").map_err(|why| redact_token(&why))?;
        WarmBase::of(&out).ok_or_else(|| "warm save: the plugin gave no base `name`".into())
    }

    /// Deletes a warm base, by its name or (`by_id`) its id (`warm delete`).
    pub async fn warm_delete(&self, provider: &SandboxProvider, name_or_id: &str, by_id: bool) -> Result<(), String> {
        let given = sandbox_id(name_or_id)?;
        let done = self.run(provider, &["warm", "delete", if by_id { "--id" } else { "--name" }, given]).await.map(|_| ());
        self.forget_lists(provider);
        done
    }

    /// Destroys a sandbox, one already gone counted as destroyed: whether
    /// it was still there. A plugin's `destroy` is idempotent (the spec's),
    /// so one gone may answer as if it destroyed it: its `status` is asked
    /// first, and only one it said `not_found` (or whose `destroy` said so)
    /// is said not there; one whose status was not answered, there.
    pub async fn destroy_gone_ok(&self, provider: &SandboxProvider, sandbox: &str) -> Result<bool, String> {
        let existed = self.status(provider, sandbox).await.ok().map(|state| state != "not_found");
        let destroyed = self.destroy_gone_ok_fast(provider, sandbox).await?;
        Ok(destroyed && existed.unwrap_or(true))
    }

    /// As [`Sandboxes::destroy_gone_ok`], with no `status` asked first:
    /// whether it was there as `destroy` alone says it (`not_found`: not
    /// there), for a caller that needs to know only it is gone: a sweep of
    /// many ([`destroy_leftovers`]), or a thread's sandbox let go
    /// (`sandbox_links`), never kept waiting on a `status` that may hang.
    pub(crate) async fn destroy_gone_ok_fast(&self, provider: &SandboxProvider, sandbox: &str) -> Result<bool, String> {
        let sandbox = sandbox_id(sandbox)?;
        let (program, env) = self.env(provider).await?;
        let called = call(&program, &["destroy", "--", sandbox], &env, CALL_WITHIN).await.map_err(|why| redact_token(&why));
        self.forget_lists(provider);
        match coded(called?, "destroy") {
            Ok(_) => Ok(true),
            Err((Some(code), _)) if is_not_found(&code) => Ok(false),
            Err((_, why)) => Err(redact_token(&why)),
        }
    }

    /// Destroys a sandbox (idempotent, as the spec says).
    pub async fn destroy(&self, provider: &SandboxProvider, sandbox: &str) -> Result<(), String> {
        let sandbox = sandbox_id(sandbox)?;
        let done = self.run(provider, &["destroy", "--", sandbox]).await.map(|_| ());
        self.forget_lists(provider);
        done
    }

    pub(crate) fn forget_lists(&self, provider: &SandboxProvider) {
        self.forget_lists_by_id(provider.id.as_str());
    }

    /// Forgets a provider's lists, and any read of them still under way.
    pub(crate) fn forget_lists_by_id(&self, provider_id: &str) {
        let mut lists = self.lists.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        lists.forget(provider_id);
        lists.last_miss_refresh.remove(provider_id);
    }

    /// Makes a thread's sandbox (v1.1): its id. The plugin is told its time.
    /// Refused as heavy jobs' `create` is, so whether the next provider in
    /// order may be tried is the one rule ([`PluginError::failover_eligible`]).
    pub async fn create_thread_sandbox(&self, provider: &SandboxProvider, asked: &ThreadSandbox) -> Result<String, PluginError> {
        self.create_thread_sandbox_said(provider, asked).await.map(|(id, _)| id)
    }

    /// As [`Sandboxes::create_thread_sandbox`], with the base the plugin
    /// says it started from (`image` in its answer, optional), so a thread
    /// that named one is never left on another.
    pub async fn create_thread_sandbox_said(&self, provider: &SandboxProvider, asked: &ThreadSandbox) -> Result<(String, Option<String>), PluginError> {
        // A size's name is no base: a thread's sandbox is always of the
        // provider's base size, and its plugin would read it as a size.
        if let Some(image) = asked.image.as_deref().filter(|i| *i != pill_proto::sandbox_jobs::SANDBOX_IMAGE_DEFAULT && provider.names_size(i)) {
            return Err(PluginError { code: Some(SIZE_REFUSED.into()), message: format!("{}: {}", provider.name, pill_proto::places::size_not_a_base(image)), transport: false, leaked: false });
        }
        // Its plugin cannot be run here, its key is not kept, or it does not
        // say what `create` takes now: it can make nothing now, and another
        // may.
        let (program, env, takes) = self.thread_env(provider).await.map_err(|why| PluginError::transport(redact_token(&why)))?;
        // It cannot make one as asked (isolated, closed): another may.
        let refused = |why: String| PluginError { code: None, message: why, transport: false, leaked: false };
        let args = thread_create_args(asked, &takes).map_err(|why| refused(format!("{}: {why}", provider.name)))?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let within = THREAD_CREATE_WITHIN;
        // Not run, or no answer in time: the provider, not the ask.
        let called = call_env(&program, &args, &env, &[(TIMEOUT_VAR, within.as_secs().to_string())], within, None).await.map_err(|why| PluginError::transport(redact_token(&why)))?;
        let out = match answer_err(called, "create").map_err(|e| PluginError { message: redact_token(&e.message), ..e }).map_err(|e| base_refused(e, asked.image.as_deref())) {
            Ok(out) => {
                self.clear_provider_paused(provider.id.as_str());
                out
            }
            Err(e) => {
                // Paused by its operator: skipped where another is tried
                // first, and shown so, until it answers otherwise. Any other
                // answer of the plugin's own says it is not paused now.
                if is_provider_paused(e.code.as_deref(), &e.message) {
                    self.note_provider_paused(&provider.id, &e.message);
                } else if !e.transport && !e.leaked {
                    self.clear_provider_paused(provider.id.as_str());
                }
                return Err(e);
            }
        };
        // An answer with no usable id is the provider's failing.
        let id = out["id"].as_str().ok_or_else(|| refused("create: the plugin gave no sandbox `id`".into()))?;
        let id = sandbox_id(id).map_err(refused)?.to_owned();
        self.forget_lists(provider);
        Ok((id, image_said(&out)))
    }

    /// The private HTTPS address of `port` in a sandbox (v1.1 `endpoint`),
    /// never a public one: `--public` is never asked, and an answer that is
    /// not `https://` and private is refused. The address holds a key: it
    /// is never put in an error. With `loopback_http`, a plain `http://`
    /// address on this machine is taken too (tests alone).
    pub async fn endpoint(&self, provider: &SandboxProvider, sandbox: &str, port: u16, loopback_http: bool) -> Result<String, String> {
        self.private_endpoint(provider, sandbox, port, loopback_http).await.map(|e| e.url)
    }

    /// As [`Sandboxes::endpoint`], with the headers its private address
    /// takes (v1.2 `endpoint.headers`): each checked ([`endpoint_headers`]),
    /// none ever put in an error.
    pub async fn private_endpoint(&self, provider: &SandboxProvider, sandbox: &str, port: u16, loopback_http: bool) -> Result<SandboxEndpoint, String> {
        if !provider.supports_threads() {
            return Err(format!("{} gives no address into its sandboxes", provider.name));
        }
        if port == 0 {
            return Err("a port is 1 to 65535".into());
        }
        let sandbox = sandbox_id(sandbox)?;
        let port = port.to_string();
        let out = self.run(provider, &["endpoint", "--", sandbox, "--port", &port]).await.map_err(|why| redact_token(&why))?;
        if out["public"].as_bool() != Some(false) {
            return Err("endpoint: the plugin did not say the address is private".into());
        }
        let url = out["url"].as_str().map(str::trim).unwrap_or_default();
        let ok = url.starts_with("https://") || (loopback_http && url.starts_with("http://") && loopback_host(url));
        if !ok {
            return Err("endpoint: the plugin gave no https:// address".into());
        }
        let headers = endpoint_headers(&out["headers"])?;
        // Its own key is never what the address takes: a provider that
        // has no key of the address's own fails closed instead.
        let keys = self.key_values(provider);
        if headers.values().any(|v| keys.iter().any(|k| k.len() >= 4 && v.contains(k.as_str()))) {
            return Err("endpoint: the plugin gave the provider's own key as the address's header: refused".into());
        }
        Ok(SandboxEndpoint { url: url.to_owned(), headers, expires_at: endpoint_expires_at(&out["expires_at"]), lifetime: endpoint_lifetime(&out["lifetime"]) })
    }

    /// Ends every private link to `port` in a sandbox made before now (v1.4
    /// `endpoint-revoke`), never a public one: `--public` is never asked.
    /// A provider that cannot is refused before anything is run, and only
    /// an answer that says this port's private links are revoked, and
    /// whether one was open, is taken as done. Whose sandbox it is, and that the port is not the
    /// sandbox server's own, is the caller's to check first.
    pub async fn revoke_private_endpoint(&self, provider: &SandboxProvider, sandbox: &str, port: u16) -> Result<EndpointRevoked, String> {
        if !provider.effective_capabilities().endpoint_revoke {
            return Err(format!("{} does not support revoking individual preview links (stop or destroy the sandbox to invalidate them)", provider.name));
        }
        if port == 0 {
            return Err("a port is 1 to 65535".into());
        }
        let sandbox = sandbox_id(sandbox)?;
        let asked = port.to_string();
        let out = self.run(provider, &["endpoint-revoke", "--", sandbox, "--port", &asked]).await.map_err(|why| redact_token(&why))?;
        if out["revoked"].as_bool() != Some(true) {
            return Err("endpoint-revoke: the plugin did not say the links are revoked".into());
        }
        if out["public"].as_bool() != Some(false) {
            return Err("endpoint-revoke: the plugin did not say it was the private links it revoked".into());
        }
        if out["port"].as_u64() != Some(u64::from(port)) {
            return Err("endpoint-revoke: the plugin did not say it was this port's links it revoked".into());
        }
        let was_open = out["was_open"].as_bool().ok_or("endpoint-revoke: the plugin did not say whether a link was open")?;
        Ok(EndpointRevoked { port, public: false, revoked: true, was_open })
    }

    /// Every value of a provider's kept secret never to be shown.
    fn key_values(&self, provider: &SandboxProvider) -> Vec<String> {
        self.watched(provider.credential.as_deref())
    }

    /// Whether a provider's sandboxes are reached only on a server bound to
    /// every interface: an integrated provider's as pill.dev knows its
    /// plugin, a custom plugin's as its `describe` says (read now if not
    /// yet; not said, or not read: loopback, the tighter).
    pub async fn binds_all_interfaces(&self, provider: &SandboxProvider) -> bool {
        if provider.kind == SandboxKind::Integrated && pill_proto::places::integrated_binds_all(&provider.plugin) {
            return true;
        }
        let Ok(program) = program_of(provider) else { return false };
        let known = self.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&program).cloned();
        match known {
            Some(d) => d.binds_all,
            None => self.describe_provider(provider).await.is_ok_and(|d| d.binds_all),
        }
    }

    /// Wakes a stopped sandbox (v1.1 `resume`). The plugin is told its time.
    pub async fn resume(&self, provider: &SandboxProvider, sandbox: &str) -> Result<ResumeOutcome, String> {
        if !provider.effective_capabilities().resume {
            return Err(format!("{} cannot wake a stopped sandbox", provider.name));
        }
        let sandbox = sandbox_id(sandbox)?;
        let (program, env) = self.env(provider).await?;
        let within = RESUME_WITHIN;
        let called = call_env(&program, &["resume", "--", sandbox], &env, &[(TIMEOUT_VAR, within.as_secs().to_string())], within, None).await.map_err(|why| redact_token(&why))?;
        self.forget_lists(provider);
        let said = coded(called, "resume");
        // Paused by its operator: kept so until it answers otherwise. Any
        // other answer of the plugin's own (one with a code) says it is not
        // paused now; one with neither says nothing of it.
        match &said {
            Err((code, why)) if is_provider_paused(code.as_deref(), why) => {
                self.note_provider_paused(&provider.id, why);
            }
            Ok(_) | Err((Some(_), _)) => self.clear_provider_paused(provider.id.as_str()),
            Err((None, _)) => {}
        }
        resume_outcome(said)
    }

    /// A sandbox's state as its plugin says it (`status`): `starting`,
    /// `running` or `stopped`; `not_found` when it is gone.
    pub async fn status(&self, provider: &SandboxProvider, sandbox: &str) -> Result<String, String> {
        let sandbox = sandbox_id(sandbox)?;
        let (program, env) = self.env(provider).await?;
        let called = call(&program, &["status", "--", sandbox], &env, CALL_WITHIN).await?;
        match coded(called, "status") {
            Ok(out) => Ok(out["state"].as_str().unwrap_or("running").to_owned()),
            Err((Some(code), _)) if is_not_found(&code) => Ok("not_found".into()),
            Err((_, why)) => Err(redact_token(&why)),
        }
    }

    /// Runs a command in a sandbox (`exec`): its exit code, stdout and
    /// stderr, with any secret the plugin was given redacted.
    pub async fn exec_in(&self, provider: &SandboxProvider, sandbox: &str, command: &[&str], stdin: Option<Vec<u8>>, within: Duration) -> Result<(Option<i32>, String, String), String> {
        let sandbox = sandbox_id(sandbox)?;
        let (program, env) = self.env(provider).await?;
        let mut args = vec!["exec", "--", sandbox];
        args.extend_from_slice(command);
        let called = call_env(&program, &args, &env, &timed(within), within, stdin).await.map_err(|why| redact_token(&why))?;
        Ok((called.code, called.stdout, called.stderr))
    }

    async fn run(&self, provider: &SandboxProvider, args: &[&str]) -> Result<Value, String> {
        let (program, env) = self.env(provider).await?;
        let called = call(&program, args, &env, CALL_WITHIN).await?;
        answer(called, args.first().copied().unwrap_or(""))
    }

    /// Stops a sandbox: synced back first, or with `kill` now. What the
    /// provider said became of it; one it says is gone (`not_found`) is
    /// [`StopOutcome::NotFound`], never a failure to try again.
    pub async fn stop(&self, provider: &SandboxProvider, sandbox: &str, kill: bool) -> Result<StopOutcome, String> {
        let sandbox = sandbox_id(sandbox)?;
        let action = if kill { "kill" } else { "stop" };
        let (program, env) = self.env(provider).await?;
        let called = call(&program, &[action, "--", sandbox], &env, CALL_WITHIN).await.map_err(|why| redact_token(&why));
        self.forget_lists(provider);
        stop_outcome(coded(called?, action))
    }

    /// How many are active: as it counts them, or as many as its list
    /// holds when it lists them and gives no count.
    pub async fn count(&self, provider: &SandboxProvider) -> Result<u32, String> {
        if !provider.fields.active_count {
            if !provider.fields.live_sandboxes {
                return Err(format!("{} reports no count", provider.name));
            }
            return Ok(self.all(provider, false).await?.len().min(u32::MAX as usize) as u32);
        }
        let out = self.run(provider, &["count"]).await?;
        out["active"].as_u64().map(|n| n.min(u32::MAX as u64) as u32).ok_or_else(|| "count: no `active` number".into())
    }

    /// Every item of a list, followed through its pages.
    async fn all(&self, provider: &SandboxProvider, warm: bool) -> Result<Vec<Value>, String> {
        self.all_read(provider, warm).await.map(|(items, _)| items)
    }

    /// As [`Sandboxes::all`], and whether the provider was asked for it now
    /// (else it is what was kept of an earlier read, within [`LIST_FRESH`]).
    async fn all_read(&self, provider: &SandboxProvider, warm: bool) -> Result<(Vec<Value>, bool), String> {
        let key = (provider.id.to_string(), warm);
        let gen_before = {
            let lists = self.lists.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((at, items)) = lists.entries.get(&key) {
                let elapsed = at.elapsed();
                if elapsed < LIST_FRESH {
                    let mut out = items.clone();
                    if !warm {
                        advance_up_s(&mut out, elapsed.as_secs());
                    }
                    return Ok((out, false));
                }
            }
            lists.gen_of(provider.id.as_str())
        };
        // As of when it was asked, so a slow read neither stays fresh longer
        // nor says its sandboxes were up for less time than they were.
        let fetched_at = Instant::now();
        let items = follow(
            |cursor| async move {
                let mut args: Vec<&str> = if warm { vec!["warm", "list"] } else { vec!["list"] };
                if let Some(cursor) = cursor.as_deref() {
                    args.extend(["--cursor", cursor]);
                }
                self.run(provider, &args).await
            },
            if warm { "bases" } else { "sandboxes" },
            PAGES_WITHIN,
        )
        .await?;
        {
            let mut lists = self.lists.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Forgotten while it was read: what it saw may be gone, so kept for no one.
            if lists.gen_of(provider.id.as_str()) == gen_before {
                lists.entries.insert(key, (fetched_at, items.clone()));
            }
        }
        Ok((items, true))
    }

    /// One page of a provider's sandboxes or warm bases, searched.
    pub async fn list(&self, provider: &SandboxProvider, asked: &SandboxesList) -> Result<Value, String> {
        let warm = asked.list == SandboxList::Warm;
        let fields = provider.fields;
        if warm && !fields.warm_bases {
            return Err(format!("{} does not report warm bases", provider.name));
        }
        if !warm && !fields.live_sandboxes {
            return Err(format!("{} reports a count of its sandboxes, not a list", provider.name));
        }
        let all = self.all(provider, warm).await.map_err(|why| not_listed(provider, warm, &why))?;
        Ok(page_of(all, asked, fields))
    }

    /// A provider's active sandboxes as the member's list starts from, and a
    /// project's thread's live list too ([`thread_page`]): its own list
    /// where it gives one (each item with only the fields it reports), else
    /// none, and whether that list was cut at its most.
    pub async fn member_items(&self, provider: &SandboxProvider) -> Result<(Vec<Value>, bool), String> {
        if !provider.fields.live_sandboxes {
            return Ok((Vec::new(), false));
        }
        let all = self.all(provider, false).await?;
        Ok((kept_items(&all, false, provider.fields), all.len() >= LIST_MOST))
    }

    /// `sandbox` as its provider's list has it ([`Sandboxes::member_items`]),
    /// if it does. One the kept list does not show may have been made since:
    /// the provider is asked again, at most once per [`LIST_FRESH`] whatever
    /// is looked for (until this hub changes something there), so ids that
    /// are not there never cost it a read each.
    pub(crate) async fn member_item_for_lookup(&self, provider: &SandboxProvider, sandbox: &str) -> Result<Option<Value>, String> {
        if !provider.fields.live_sandboxes {
            return Ok(None);
        }
        let shown = |items: Vec<Value>| items.into_iter().find(|i| i["id"].as_str() == Some(sandbox)).and_then(|i| kept_items(&[i], false, provider.fields).pop());
        let (items, read_now) = self.all_read(provider, false).await?;
        let found = shown(items);
        if found.is_some() || read_now {
            return Ok(found);
        }
        {
            let mut lists = self.lists.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if lists.last_miss_refresh.get(provider.id.as_str()).is_some_and(|at| at.elapsed() < LIST_FRESH) {
                return Ok(None);
            }
            lists.last_miss_refresh.insert(provider.id.to_string(), Instant::now());
            lists.forget(provider.id.as_str());
        }
        self.all(provider, false).await.map(shown)
    }
}

/// One page of a provider's active sandboxes as the member sees them: its
/// own list ([`Sandboxes::member_items`]) with the threads' sandboxes the
/// hub keeps beside it, each once, and each said to be a thread's or a
/// job's, how it stands (`running`, `sleeping`, `starting`), and by what
/// a person reads (its thread's title, its job's command): see [`merged`].
/// Running ones come first. Beside the page, of the whole list: how many
/// run (`running`), and of those how many are neither a thread's nor a
/// job's (`running_other`: a sandbox made at the provider some other way),
/// which a provider's row, counting the hub's threads and jobs, leaves out.
pub fn member_page(items: Vec<Value>, capped: bool, bindings: MemberBindings, asked: &SandboxesList, resume: bool) -> Value {
    member_paged(merged(items, bindings, resume), asked, capped)
}

/// A page of the member's items ([`merged`]), with how many run.
fn member_paged(items: Vec<Value>, asked: &SandboxesList, capped: bool) -> Value {
    // How many run, of the whole list (not one page, not a search): what its head says.
    let running: Vec<&Value> = items.iter().filter(|i| i["state"] == "running").collect();
    let other = running.iter().filter(|i| i.get("kind").is_none()).count();
    let running = running.len();
    let mut page = paged(items, asked, capped);
    page["running"] = json!(running);
    page["running_other"] = json!(other);
    page
}

/// Why a provider's list could not be read, naming the provider: a plugin's
/// own words (`list: …`) never say whose they are.
pub(crate) fn not_listed(provider: &SandboxProvider, warm: bool, why: &str) -> String {
    format!("{} could not list its {}: {why}", provider.name, if warm { "warm bases" } else { "sandboxes" })
}

/// One provider's part of a list of several: its items (ready to be paged)
/// and whether they were cut at their most, or why it has none to give.
pub type Part<'a> = (&'a SandboxProvider, Result<(Vec<Value>, bool), String>);

/// One page of several providers' active sandboxes: each item says its
/// `provider` (an id), and `providers` names every one asked, with an
/// `error` on each that gave no list, so one that fails never hides the
/// others nor reads as empty. An error, naming each, only when all failed.
/// `member`: the member's items, in their order and counted as
/// [`member_page`] does.
pub fn page_of_several(parts: Vec<Part<'_>>, asked: &SandboxesList, member: bool) -> Result<Value, String> {
    if parts.iter().all(|(_, got)| got.is_err()) {
        return Err(parts.into_iter().filter_map(|(_, got)| got.err()).collect::<Vec<_>>().join("; "));
    }
    let (mut all, mut capped, mut providers) = (Vec::new(), false, Vec::new());
    for (provider, got) in parts {
        let mut said = json!({ "id": provider.id, "name": provider.name });
        match got {
            Ok((items, cut)) => {
                capped |= cut;
                all.extend(items.into_iter().map(|mut item| {
                    item["provider"] = json!(provider.id);
                    item
                }));
            }
            Err(why) => said["error"] = json!(why),
        }
        providers.push(said);
    }
    let mut page = if member {
        in_member_order(&mut all);
        member_paged(all, asked, capped)
    } else {
        paged(all, asked, capped)
    };
    page["providers"] = json!(providers);
    Ok(page)
}

/// A thread's sandbox the hub keeps, as the member's list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct BoundSandbox {
    pub id: String,
    pub thread: String,
    /// The thread's title, when it has one.
    pub thread_title: Option<String>,
    /// The thread's project, by its id, when it is in one.
    pub project: Option<String>,
    /// `running`, `sleeping` or `starting`.
    pub state: &'static str,
    pub last_active_at: pill_proto::Millis,
    /// The hub's link to it, which a terminal there is asked for by
    /// (`#/terminal/<node_id>`): none where the reader is not the owner.
    pub node_id: Option<pill_proto::NodeId>,
    /// Its link is connected and takes terminals now.
    pub terminal_pty: bool,
}

/// A sandbox a heavy job made and runs in (the hub's ledger of them,
/// `sandbox-jobs.json`), with what the record says of its job.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoundJob {
    pub sandbox: String,
    pub job: String,
    /// Its command, in a few words ([`job_name_from_command`]).
    pub job_name: Option<String>,
    /// The thread that started it, its title and its project.
    pub thread: Option<String>,
    pub thread_title: Option<String>,
    pub project: Option<String>,
    /// When it was last at work: now while its job runs, else when its job
    /// ended (or started, or was asked for).
    pub last_active_at: Option<pill_proto::Millis>,
}

/// What the record says of a thread a sandbox names (`thread`, or a name
/// `pill-thr_…` as boat.dev names every sandbox it makes for one).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadFacts {
    pub title: Option<String>,
    pub project: Option<String>,
}

/// All the member's list is told beside the provider's own list.
#[derive(Clone, Debug, Default)]
pub struct MemberBindings {
    pub threads: Vec<BoundSandbox>,
    pub jobs: Vec<BoundJob>,
    /// Threads the provider's items name, by id.
    pub named: std::collections::HashMap<String, ThreadFacts>,
}

/// The thread a provider's item names: its `thread`, else a name
/// `pill-<thread id>` (boat.dev's for every sandbox it makes for a
/// thread, a job's or the thread's own).
pub fn named_thread(item: &Value) -> Option<String> {
    if let Some(t) = item["thread"].as_str().filter(|t| pill_proto::ThreadId::parse(t).is_ok()) {
        return Some(t.to_owned());
    }
    let name = item["name"].as_str()?.trim();
    let id = name.strip_prefix("pill-")?;
    pill_proto::ThreadId::parse(id).is_ok().then(|| id.to_owned())
}

/// Every thread id a text names, as the record writes it (`thr_` and a
/// ULID) or as a provider slugs it into a name (`thr-` and the ULID
/// lowercased: Instabox's `pill-thr-<ulid>-<suffix>` machine, Blaxel's
/// sandbox), any case; and whether any such marker (`thr_` / `thr-`) in it
/// names none that can be read (cut short, not a ULID): such a text says
/// a thread no one can be sure is seen. A `thr` not followed by `_` or `-`
/// (`thread-…`) is no marker, nor is one inside a ULID already read (one
/// ending `…THR` before `-<suffix>`); the scan still goes on within it, so
/// a `thr_` there naming a second ULID is read too.
fn thread_ids_in(text: &str) -> (Vec<pill_proto::ThreadId>, bool) {
    let lower = text.to_ascii_lowercase();
    let (mut ids, mut unread) = (Vec::new(), false);
    let (mut from, mut read_until) = (0, 0);
    while let Some(at) = lower[from..].find("thr").map(|i| from + i) {
        let after = at + "thr".len();
        if !matches!(lower.as_bytes().get(after), Some(b'_' | b'-')) {
            from = after;
            continue;
        }
        let start = after + 1;
        let ulid: String = text[start..].chars().take_while(char::is_ascii_alphanumeric).take(26).collect();
        match pill_proto::ThreadId::parse(&format!("thr_{}", ulid.to_ascii_uppercase())) {
            Ok(id) => {
                ids.push(id);
                read_until = read_until.max(start + ulid.len());
            }
            // Fail closed unless the whole `thr` lay inside a ULID read.
            Err(_) if after > read_until => unread = true,
            Err(_) => {}
        }
        from = start;
    }
    (ids, unread)
}

/// The fields of a provider's item that may name a thread a project's
/// thread's page would show (and `q` search): its `id` (Blaxel's
/// `pill-thr-…`), `name` (boat.dev's `pill-thr_…`, Instabox's
/// `pill-thr-…`), `thread` and `image`.
const THREAD_FIELDS: [&str; 4] = ["id", "name", "thread", "image"];

/// Every thread a provider's item names where a project's thread's page
/// would show it: in its `id`, `name`, `thread` or `image`, as `thr_` or
/// `thr-` ([`thread_ids_in`]).
pub fn threads_named(item: &Value) -> Vec<pill_proto::ThreadId> {
    THREAD_FIELDS.iter().filter_map(|k| item[*k].as_str()).flat_map(|t| thread_ids_in(t).0).collect()
}

/// Whether a text names only threads the caller sees (`seen`): none at
/// all, or each `thr_` / `thr-` it carries read and seen.
fn names_seen_alone(text: &str, seen: &std::collections::HashSet<pill_proto::ThreadId>) -> bool {
    let (ids, unread) = thread_ids_in(text);
    !unread && ids.iter().all(|t| seen.contains(t))
}

/// A project's thread's page keeps a provider's word of a thread only
/// where the caller sees that thread (`seen`), so neither the page nor a
/// search of it (`q`) names a thread across a sealed wall:
/// - an item whose `id` names a thread it does not see (Blaxel's
///   `pill-thr-…`), or a `thr_` / `thr-` it cannot read, is dropped
///   whole: its id cannot be scrubbed and still be the item;
/// - an item's `thread` that is not a thread it sees is dropped (fail
///   closed: one that is no thread id at all, too), and with it the job the
///   provider says the item is for (`job`): whose it is cannot be told;
/// - so is a `name` or `image` that says one (`pill-thr_…`,
///   `pill-thr-…`, any case), or a `thr_` / `thr-` it cannot read.
fn scrub_unseen(items: &mut Vec<Value>, seen: &std::collections::HashSet<pill_proto::ThreadId>) {
    items.retain_mut(|item| {
        // An `id` that is not words cannot be read for a thread: dropped whole.
        if !item.get("id").is_none_or(|id| id.as_str().is_some_and(|id| names_seen_alone(id, seen))) {
            return false;
        }
        let Some(map) = item.as_object_mut() else { return true };
        let thread_seen = map.get("thread").and_then(Value::as_str).and_then(|t| pill_proto::ThreadId::parse(t).ok()).is_some_and(|t| seen.contains(&t));
        if !thread_seen {
            map.remove("thread");
            map.remove("job");
        }
        // A `name` or `image` that is not words cannot be read either: gone.
        for field in ["name", "image"] {
            if !map.get(field).is_none_or(|v| v.as_str().is_some_and(|text| names_seen_alone(text, seen))) {
                map.remove(field);
            }
        }
        true
    });
}

/// A job's command as a person reads it, in a line of at most
/// [`JOB_NAME_MOST`] characters: what it does, its setup dropped. The
/// command is split into its parts (at `;`, `&&`, `||` and new lines, never
/// inside quotes); a part that only sets up (`set …`, `export …`, `shopt`,
/// `umask`, `cd …`, a `#` comment) is left out, and `bash -lc '…'` or
/// `sh -c "…"` is read for what it runs. The parts left are joined as
/// they were; a command that only sets up is said as its first part. No
/// user part of an address nor link's key is in it
/// ([`pill_proto::link_tokens::redact`]): a running job's row has them still.
pub fn job_name_from_command(cmd: &str) -> String {
    let cmd = &pill_proto::link_tokens::redact(cmd);
    let mut kept: Vec<(&'static str, String)> = Vec::new();
    let mut first: Option<String> = None;
    job_parts(cmd, 0, &mut kept, &mut first);
    let line = if kept.is_empty() {
        first.unwrap_or_default()
    } else {
        kept.iter().enumerate().map(|(i, (sep, part))| if i == 0 { part.clone() } else { format!("{sep}{part}") }).collect::<String>()
    };
    if line.chars().count() <= JOB_NAME_MOST {
        return line;
    }
    let cut: String = line.chars().take(JOB_NAME_MOST - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The parts of `cmd` that do something, each with the separator before it
/// (`" && "`, `" || "`, `"; "`), into `kept`; the first part at all (a
/// comment aside) into `first`. `depth` bounds shells within shells.
fn job_parts(cmd: &str, depth: u8, kept: &mut Vec<(&'static str, String)>, first: &mut Option<String>) {
    for (sep, raw) in split_parts(cmd) {
        let part = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if part.is_empty() || part.starts_with('#') {
            continue;
        }
        if first.is_none() {
            *first = Some(part.clone());
        }
        if let Some(inner) = shell_wrapped(&part).filter(|_| depth < 3) {
            let before = kept.len();
            job_parts(&inner, depth + 1, kept, first);
            // The wrapper's own separator goes before what it ran.
            if let Some(at) = kept.get_mut(before) {
                at.0 = sep;
            }
            continue;
        }
        if is_setup(&part) {
            continue;
        }
        kept.push((sep, part));
    }
}

/// Whether a part only sets up the shell for what follows.
fn is_setup(part: &str) -> bool {
    let word = part.split(' ').next().unwrap_or("");
    matches!(word, "set" | "export" | "shopt" | "umask" | "cd" | "pushd")
}

/// What `bash -lc '…'`, `sh -c "…"` (or `zsh`, `dash`, with any flags before
/// `-c`) runs, unquoted; `None` for any other part.
fn shell_wrapped(part: &str) -> Option<String> {
    let mut words = part.splitn(2, ' ');
    let shell = words.next()?;
    let shell = shell.rsplit('/').next().unwrap_or(shell);
    if !matches!(shell, "bash" | "sh" | "zsh" | "dash") {
        return None;
    }
    let mut rest = words.next()?.trim_start();
    // Flags up to the one that ends in `c` (`-c`, `-lc`, `-euc`).
    loop {
        let (flag, after) = rest.split_once(' ')?;
        if !flag.starts_with('-') || flag.starts_with("--") {
            return None;
        }
        rest = after.trim_start();
        if flag.ends_with('c') {
            break;
        }
        // `-o pipefail`, `-euo pipefail`: the option's word goes with it.
        if flag.ends_with('o') {
            rest = rest.split_once(' ')?.1.trim_start();
        }
    }
    let q = rest.chars().next()?;
    if q == '\'' || q == '"' {
        let body = rest.strip_prefix(q)?;
        let end = body.rfind(q)?;
        return Some(body[..end].to_owned());
    }
    Some(rest.to_owned())
}

/// `cmd` cut at `;`, `&&`, `||` and new lines outside quotes, each part
/// with the separator before it (the first's is empty).
fn split_parts(cmd: &str) -> Vec<(&'static str, String)> {
    let mut parts = Vec::new();
    let mut sep: &'static str = "";
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                cur.push(c);
            }
            (Some(_), '\\') => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, '\\') => {
                // A line continued: one line.
                match chars.next() {
                    Some('\n') => cur.push(' '),
                    Some(n) => {
                        cur.push(c);
                        cur.push(n);
                    }
                    None => cur.push(c),
                }
            }
            (None, ';' | '\n') => {
                parts.push((sep, std::mem::take(&mut cur)));
                sep = "; ";
            }
            (None, '&') if chars.peek() == Some(&'&') => {
                chars.next();
                parts.push((sep, std::mem::take(&mut cur)));
                sep = " && ";
            }
            (None, '|') if chars.peek() == Some(&'|') => {
                chars.next();
                parts.push((sep, std::mem::take(&mut cur)));
                sep = " || ";
            }
            (None, c) => cur.push(c),
        }
    }
    parts.push((sep, cur));
    // A separator that led to nothing (a blank line, `a;;b`) gives way to
    // the next one's.
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut pending: Option<&'static str> = None;
    for (sep, part) in parts {
        if part.trim().is_empty() {
            pending.get_or_insert(sep);
            continue;
        }
        out.push((pending.take().map(|p| if p.is_empty() { sep } else { p }).unwrap_or(sep), part));
    }
    out
}

/// The most characters of a job's name ([`job_name_from_command`]).
pub const JOB_NAME_MOST: usize = 100;

/// Where a state stands in the member's list: running first, then
/// starting, then asleep.
fn state_rank(state: &str) -> u8 {
    match state {
        "running" => 0,
        "starting" => 1,
        "sleeping" => 2,
        _ => 3,
    }
}

/// The provider's sandboxes and the threads' the hub keeps, each once: a
/// thread's that the provider lists too takes its resources and age, and
/// is a thread's; one it does not list is added. Each says its `kind`
/// (`thread` or `job`), its `state`, and whether it can be woken. Only a
/// sandbox the hub keeps for a thread is a thread's: a heavy job's sandbox
/// names the thread that started it too (`--thread`), and stays a job's;
/// one the hub's ledger of jobs holds says its job (`job`, `job_name`).
/// Every one that names a thread the record has says its title
/// (`thread_title`) and its project as the record has it. A thread's says
/// its link (`node_id`) where the reader may open a terminal by it; each
/// says whether one can be opened there now (`terminal_pty`), a job's or a
/// provider's own never. Running ones first, then starting, then asleep;
/// each the most recently active first.
pub fn merged(mut items: Vec<Value>, bindings: MemberBindings, resume: bool) -> Vec<Value> {
    let MemberBindings { threads: bound, jobs, named } = bindings;
    let state_of = |item: &Value| item["state"].as_str().unwrap_or("running").to_owned();
    let titled = |map: &mut serde_json::Map<String, Value>, title: Option<String>, project: Option<String>| {
        if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
            map.insert("thread_title".into(), json!(title.trim()));
        }
        if let Some(project) = project {
            map.insert("project".into(), json!(project));
        }
    };
    for item in items.iter_mut() {
        let thread = named_thread(item);
        // A job's only on evidence: the provider says so, or it is named
        // for a thread (`pill-thr_…`, boat.dev's for every sandbox a thread
        // or its jobs make) or for a job (`pill-job-…`). Any other sandbox
        // of a provider's says nothing of what it runs.
        let named_job = item["name"].as_str().is_some_and(|n| n.trim().starts_with("pill-job-"));
        let said_job = item["kind"] == "job" || item["job"].is_string();
        let named_for_thread = item["name"].as_str().is_some_and(|n| n.trim().strip_prefix("pill-").is_some_and(|t| pill_proto::ThreadId::parse(t).is_ok()));
        let Some(map) = item.as_object_mut() else { continue };
        if said_job || named_job || named_for_thread {
            map.insert("kind".into(), json!("job"));
        } else {
            map.remove("kind");
        }
        map.insert("state".into(), json!("running"));
        if let Some(thread) = thread {
            let facts = named.get(&thread).cloned();
            map.insert("thread".into(), json!(thread));
            if let Some(facts) = facts {
                titled(map, facts.title, facts.project);
            }
        }
    }
    for j in jobs {
        let Some(map) = items.iter_mut().find(|i| i["id"].as_str() == Some(j.sandbox.as_str())).and_then(Value::as_object_mut) else { continue };
        bind_job(map, &j);
        if let Some(at) = j.last_active_at.filter(|at| *at > 0) {
            map.insert("last_active_at".into(), json!(at));
        }
        titled(map, None, j.project);
    }
    for b in bound {
        let at = items.iter().position(|i| i["id"].as_str() == Some(b.id.as_str()));
        let item = match at {
            Some(at) => &mut items[at],
            None => {
                items.push(json!({ "id": b.id }));
                items.last_mut().expect("just pushed")
            }
        };
        let Some(map) = item.as_object_mut() else { continue };
        map.insert("kind".into(), json!("thread"));
        map.insert("state".into(), json!(b.state));
        map.insert("thread".into(), json!(b.thread));
        map.remove("job");
        map.remove("job_name");
        match b.thread_title.filter(|t| !t.trim().is_empty()) {
            Some(title) => map.insert("thread_title".into(), json!(title.trim())),
            None => map.remove("thread_title"),
        };
        match b.project {
            Some(project) => map.insert("project".into(), json!(project)),
            None => map.remove("project"),
        };
        if b.last_active_at > 0 {
            map.insert("last_active_at".into(), json!(b.last_active_at));
        }
        if let Some(node) = &b.node_id {
            map.insert("node_id".into(), json!(node));
        }
        map.insert("terminal_pty".into(), json!(b.node_id.is_some() && b.terminal_pty));
    }
    for item in items.iter_mut() {
        let wake = resume && state_of(item) == "sleeping";
        if let Some(map) = item.as_object_mut() {
            map.insert("can_wake".into(), json!(wake));
            map.entry("terminal_pty").or_insert(json!(false));
        }
    }
    in_member_order(&mut items);
    items
}

/// The member's order: running first, then starting, then asleep, each the
/// most recently active first. Stable: the provider's own order where
/// nothing else tells them apart.
fn in_member_order(items: &mut [Value]) {
    items.sort_by(|a, b| {
        let rank = |i: &Value| state_rank(i["state"].as_str().unwrap_or(""));
        let active = |i: &Value| i["last_active_at"].as_i64().unwrap_or(i64::MIN);
        let up = |i: &Value| i["up_s"].as_u64().unwrap_or(u64::MAX);
        rank(a).cmp(&rank(b)).then_with(|| active(b).cmp(&active(a))).then_with(|| up(a).cmp(&up(b)))
    });
}

/// Whether a URL's host is a loopback IP address (`127.x`, `[::1]`).
pub fn loopback_host(url: &str) -> bool {
    let Ok(uri) = url.parse::<hyper::Uri>() else { return false };
    let Some(host) = uri.host() else { return false };
    host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Reads a paged list until `next` is null: at most [`LIST_MOST`] items and
/// [`PAGES_MOST`] pages, all of them `within` this long. A page that would
/// pass the deadline is let go (and its plugin with it).
pub async fn follow<F, Fut>(mut ask: F, key: &str, within: Duration) -> Result<Vec<Value>, String>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: std::future::Future<Output = Result<Value, String>>,
{
    let until = tokio::time::Instant::now() + within;
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..PAGES_MOST {
        let out = tokio::time::timeout_at(until, ask(cursor.clone())).await.map_err(|_| format!("the list's pages took more than {} s", within.as_secs()))??;
        let page = out[key].as_array().ok_or_else(|| format!("the list gives no `{key}`"))?;
        items.extend(page.iter().cloned());
        if items.len() >= LIST_MOST {
            items.truncate(LIST_MOST);
            return Ok(items);
        }
        match out["next"].as_str().filter(|n| !n.is_empty()) {
            Some(next) if seen.insert(next.to_owned()) => cursor = Some(next.to_owned()),
            Some(_) => return Err("the list's pages go round: a cursor came back twice".into()),
            None => return Ok(items),
        }
    }
    Err(format!("the list goes on past {PAGES_MOST} pages"))
}

/// What the client is given of a list: one page, filtered, with only the
/// fields the provider reports.
pub fn page_of(all: Vec<Value>, asked: &SandboxesList, fields: SandboxFields) -> Value {
    let capped = all.len() >= LIST_MOST;
    paged(kept_items(&all, asked.list == SandboxList::Warm, fields), asked, capped)
}

/// The fields of a live sandbox's item that are numbers (its age and
/// sizes): kept only as a number (or null), never as words.
const LIVE_NUMBERS: [&str; 5] = ["up_s", "cpu", "vcpu", "ram_gb", "mem_gb"];

/// Each item of a list with only the fields the provider reports.
fn kept_items(all: &[Value], warm: bool, fields: SandboxFields) -> Vec<Value> {
    let keep = |item: &Value| -> Value {
        let Some(map) = item.as_object() else { return Value::Null };
        let mut out = serde_json::Map::new();
        let allowed: &[(&str, bool)] = if warm {
            &[("name", true), ("id", true), ("state", true), ("gb", true), ("saved_at", true)]
        } else {
            &[
                ("id", true),
                ("name", true),
                ("thread", fields.owning_thread),
                ("project", fields.owning_thread),
                ("image", fields.image),
                ("up_s", fields.age),
                ("cpu", fields.resources),
                ("vcpu", fields.resources),
                ("ram_gb", fields.resources),
                ("mem_gb", fields.resources),
                // A provider may say a sandbox is a job's; nothing else is taken of it.
                ("kind", true),
                // Which job's (`create --job`), as a job's id alone.
                ("job", fields.owning_thread),
            ]
        };
        for (name, shown) in allowed {
            if let (true, Some(v)) = (*shown, map.get(*name)) {
                // A live sandbox's name and image are words or nothing.
                if !warm && matches!(*name, "name" | "image") && !v.is_string() {
                    continue;
                }
                // Its age and sizes are numbers or nothing: never words a
                // plugin could carry a thread in past the scrub.
                if !warm && LIVE_NUMBERS.contains(name) && !(v.is_number() || v.is_null()) {
                    continue;
                }
                if *name == "kind" && v != "job" {
                    continue;
                }
                // A job's id or nothing: never words past the scrub.
                if *name == "job" && !v.as_str().is_some_and(|j| pill_proto::JobId::parse(j).is_ok()) {
                    continue;
                }
                out.insert((*name).to_owned(), v.clone());
            }
        }
        Value::Object(out)
    };
    // A live sandbox whose `id` is not words is no item: it cannot be
    // scrubbed or acted on, and is dropped whole.
    all.iter().filter(|item| warm || item.get("id").is_none_or(Value::is_string)).map(keep).filter(|v| v.is_object() && v.as_object().is_some_and(|m| !m.is_empty())).collect()
}

/// Says on a sandbox's item (`map`) that it is job `j`'s: its job, the job's
/// command in a few words, its thread and that thread's title, each where
/// it has one. Never its project: what a list is filtered by stays the
/// provider's word.
fn bind_job(map: &mut serde_json::Map<String, Value>, j: &BoundJob) {
    map.insert("kind".into(), json!("job"));
    map.insert("job".into(), json!(j.job));
    if let Some(name) = j.job_name.as_deref().filter(|n| !n.is_empty()) {
        map.insert("job_name".into(), json!(name));
    }
    if let Some(thread) = &j.thread {
        map.insert("thread".into(), json!(thread));
    }
    if let Some(title) = j.thread_title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        map.insert("thread_title".into(), json!(title));
    }
}

/// One page of a provider's active sandboxes as a project's thread sees
/// them: the provider's own list ([`Sandboxes::member_items`]), each a job
/// in `jobs` names told whose it is ([`bind_job`]) before it is searched
/// and paged, so `q` finds a sandbox by its job. `jobs` holds only what the
/// thread may read of (the hub's `agent_jobs`): nothing is bound otherwise.
/// Before either, a thread the provider names that the caller does not
/// see (`seen`, the hub's `agent_seen_threads`) is scrubbed from each
/// item's `thread`, `name` and `image` (`thr_` or `thr-`, any case), and an
/// item whose `id` names one is dropped ([`scrub_unseen`]): never shown,
/// never found by `q`.
pub fn thread_page(items: Vec<Value>, jobs: &[BoundJob], seen: &std::collections::HashSet<pill_proto::ThreadId>, asked: &SandboxesList, capped: bool) -> Value {
    paged(thread_items(items, jobs, seen), asked, capped)
}

/// Those of one project's, under any of its `labels`: a provider keeps a
/// project by its name or by its id, and may have some under each. A blank
/// label is no project's.
pub fn of_project(mut items: Vec<Value>, labels: &[String]) -> Vec<Value> {
    items.retain(|i| i["project"].as_str().is_some_and(|p| !p.is_empty() && labels.iter().any(|l| l == p)));
    items
}

/// The items of [`thread_page`], scrubbed and bound, before they are
/// searched and paged.
pub fn thread_items(mut items: Vec<Value>, jobs: &[BoundJob], seen: &std::collections::HashSet<pill_proto::ThreadId>) -> Vec<Value> {
    scrub_unseen(&mut items, seen);
    for j in jobs {
        if let Some(map) = items.iter_mut().find(|i| i["id"].as_str() == Some(j.sandbox.as_str())).and_then(Value::as_object_mut) {
            bind_job(map, j);
        }
    }
    items
}

/// One page of the items, searched and filtered by project.
fn paged(items: Vec<Value>, asked: &SandboxesList, capped: bool) -> Value {
    let mut projects: Vec<String> = items.iter().filter_map(|i| i["project"].as_str().map(str::to_owned)).collect();
    projects.sort();
    projects.dedup();
    let words: Vec<String> = asked.q.as_deref().unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
    let found: Vec<Value> = items
        .into_iter()
        .filter(|i| asked.project.as_deref().is_none_or(|p| p.is_empty() || i["project"].as_str() == Some(p)))
        .filter(|i| {
            let text = ["id", "name", "thread", "project", "image", "thread_title", "job", "job_name", "kind", "state"].iter().filter_map(|k| i[*k].as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
            words.iter().all(|w| text.contains(w.as_str()))
        })
        .collect();
    let per = asked.per_page.unwrap_or(PER_PAGE).clamp(1, PER_PAGE_MOST);
    let total = found.len() as u32;
    let pages = total.div_ceil(per).max(1);
    let page = asked.page.max(1).min(pages);
    let from = ((page - 1) * per) as usize;
    let items: Vec<Value> = found.into_iter().skip(from).take(per as usize).collect();
    json!({ "items": items, "total": total, "page": page, "per_page": per, "pages": pages, "projects": projects, "capped": capped })
}

#[cfg(test)]
mod page_of_tests {
    use super::*;

    fn bound(id: &str, state: &'static str) -> BoundSandbox {
        BoundSandbox { id: id.into(), thread: format!("thr_{id}"), thread_title: None, project: Some("prj_1".into()), state, last_active_at: 7, node_id: None, terminal_pty: false }
    }
    fn threads(bound: Vec<BoundSandbox>) -> MemberBindings {
        MemberBindings { threads: bound, ..MemberBindings::default() }
    }
    fn by_id<'a>(items: &'a [Value], id: &str) -> &'a Value {
        items.iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("{id} in {items:?}"))
    }
    const T1: &str = "thr_01JD0000000000000000000001";
    const T2: &str = "thr_01JD0000000000000000000002";

    fn named(id: &str, name: &str) -> SandboxProvider {
        serde_json::from_value(json!({ "id": id, "name": name, "kind": "custom", "plugin": "/opt/p", "fields": { "live_sandboxes": true, "owning_thread": true }, "added_at": 0 })).unwrap()
    }

    /// Several providers on one page: each item says whose it is, one that
    /// failed is named with why beside the others' items, and only all of
    /// them failing is an error, naming each.
    #[test]
    fn one_provider_that_fails_never_hides_the_others() {
        let (a, b, c) = (named("sbx_01JD0000000000000000000001", "Alpha"), named("sbx_01JD0000000000000000000002", "Beta"), named("sbx_01JD0000000000000000000003", "Gamma"));
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: None, project: None, page: 1, per_page: Some(2) };
        let leaked = || Err(not_listed(&b, false, "list: its answer was dropped"));
        let page = page_of_several(vec![(&a, Ok((vec![json!({ "id": "sb-1" }), json!({ "id": "sb-2" })], false))), (&b, leaked()), (&c, Ok((vec![json!({ "id": "sb-1" })], true)))], &asked, false).unwrap();
        assert_eq!((page["total"].as_u64(), page["pages"].as_u64(), page["capped"].as_bool()), (Some(3), Some(2), Some(true)), "paged as one list, cut where any was: {page}");
        assert_eq!(page["items"], json!([{ "id": "sb-1", "provider": a.id }, { "id": "sb-2", "provider": a.id }]));
        assert_eq!(page["providers"], json!([{ "id": a.id, "name": "Alpha" }, { "id": b.id, "name": "Beta", "error": "Beta could not list its sandboxes: list: its answer was dropped" }, { "id": c.id, "name": "Gamma" }]));
        // The same id at two providers is two sandboxes.
        let second = page_of_several(vec![(&a, Ok((vec![json!({ "id": "sb-1" })], false))), (&c, Ok((vec![json!({ "id": "sb-1" })], false)))], &asked, false).unwrap();
        assert_eq!(second["items"], json!([{ "id": "sb-1", "provider": a.id }, { "id": "sb-1", "provider": c.id }]));
        // One with none is no failure.
        assert_eq!(page_of_several(vec![(&a, Ok((Vec::new(), false))), (&b, leaked())], &asked, false).unwrap()["total"], 0);
        // All of them failing is, naming each.
        let why = page_of_several(vec![(&a, Err(not_listed(&a, false, "down"))), (&b, leaked())], &asked, false).unwrap_err();
        assert_eq!(why, "Alpha could not list its sandboxes: down; Beta could not list its sandboxes: list: its answer was dropped");
        // The member's: running first whoever's they are, counted over all.
        let member = page_of_several(vec![(&a, Ok((vec![json!({ "id": "sb-1", "state": "sleeping", "kind": "thread" })], false))), (&c, Ok((vec![json!({ "id": "sb-2", "state": "running" })], false)))], &asked, true).unwrap();
        assert_eq!((member["items"][0]["id"].as_str(), member["running"].as_u64(), member["running_other"].as_u64()), (Some("sb-2"), Some(1), Some(1)), "{member}");
    }

    /// A project's items are kept by its name or its id, whichever the
    /// provider has each under, once each and in its order; another
    /// project's are never among them.
    #[test]
    fn a_projects_items_are_kept_by_its_name_or_its_id() {
        let labels = ["Engineering".to_owned(), "prj_1".to_owned()];
        let kept = |items: Value| of_project(items.as_array().unwrap().clone(), &labels).iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(kept(json!([{ "id": "a", "project": "Engineering" }, { "id": "b", "project": "Other" }, { "id": "c" }])), ["a"]);
        assert_eq!(kept(json!([{ "id": "a", "project": "prj_1" }, { "id": "b", "project": "prj_2" }])), ["a"]);
        assert_eq!(kept(json!([{ "id": "a", "project": "prj_1" }, { "id": "b", "project": "Other" }, { "id": "c", "project": "Engineering" }, { "id": "d", "project": "prj_1" }])), ["a", "c", "d"], "some under each");
        assert!(kept(json!([{ "id": "b", "project": "Other" }, { "id": "c" }])).is_empty());
        // A project with no name never keeps what has a blank one.
        assert!(of_project(vec![json!({ "id": "d", "project": "" })], &[String::new(), "prj_1".into()]).is_empty());
    }

    /// The member's list: a thread's sandbox the provider lists is shown
    /// once, a thread's with its size; one asleep that it does not list is
    /// added; the provider's others are jobs, running.
    #[test]
    fn a_members_list_merges_the_threads_sandboxes_once_each() {
        let items = merged(vec![json!({ "id": "sb-1", "vcpu": 2 }), json!({ "id": "job-1" })], threads(vec![bound("sb-1", "running"), bound("sb-2", "sleeping")]), true);
        assert_eq!(items.len(), 3);
        // A heavy job's sandbox names the thread that started it: still a job's.
        let job_of_a_thread = merged(vec![json!({ "id": "job-2", "thread": "thr_x", "project": "prj_1" }), json!({ "id": "sb-1" })], threads(vec![bound("sb-1", "running")]), true);
        let job2 = by_id(&job_of_a_thread, "job-2");
        assert_eq!((job2["kind"].as_str(), job2["thread"].as_str()), (None, Some("thr_x")), "never a thread's, nor said to be a job's on no evidence: {job2:?}");
        assert_eq!(by_id(&job_of_a_thread, "sb-1")["kind"], "thread");
        assert_eq!(items[0], json!({ "id": "sb-1", "vcpu": 2, "kind": "thread", "state": "running", "thread": "thr_sb-1", "project": "prj_1", "last_active_at": 7, "can_wake": false, "terminal_pty": false }));
        assert_eq!(items[1], json!({ "id": "job-1", "state": "running", "can_wake": false, "terminal_pty": false }), "a plain provider's sandbox: no kind");
        assert_eq!(items[2], json!({ "id": "sb-2", "kind": "thread", "state": "sleeping", "thread": "thr_sb-2", "project": "prj_1", "last_active_at": 7, "can_wake": true, "terminal_pty": false }));
        // A provider that cannot wake one: never offered.
        let items = merged(Vec::new(), threads(vec![bound("sb-2", "sleeping")]), false);
        assert_eq!(items[0]["can_wake"], false);
        // Paged and searched as any list.
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: Some("sb-2".into()), project: None, page: 1, per_page: None };
        let page = paged(merged(vec![json!({ "id": "sb-1" })], threads(vec![bound("sb-2", "sleeping")]), true), &asked, false);
        assert_eq!((page["total"].as_u64(), page["items"][0]["id"].as_str()), (Some(1), Some("sb-2")));
        assert_eq!(page["projects"], json!(["prj_1"]));
    }

    /// A thread's sandbox says its own link and whether a terminal can be
    /// opened over it now; one with no link to say never offers one, and
    /// neither does a job's, a provider's own, or one whose provider claims
    /// a `node_id` (its plugin's words are never a link).
    #[test]
    fn a_members_list_says_a_link_of_a_threads_sandbox_alone() {
        let node = pill_proto::NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let link = |id: &str, node_id: Option<&pill_proto::NodeId>, terminal_pty| BoundSandbox { node_id: node_id.cloned(), terminal_pty, ..bound(id, "running") };
        let claimed = json!({ "node_id": "nod_01JD0000000000000000000009", "terminal_pty": true });
        let raw = |id: &str| {
            let mut item = claimed.clone();
            item["id"] = json!(id);
            item
        };
        let kept = kept_items(&[raw("job"), raw("plain"), raw("no-link")], false, SandboxFields { live_sandboxes: true, ..Default::default() });
        let bindings = MemberBindings {
            jobs: vec![BoundJob { sandbox: "job".into(), job: "job_1".into(), ..BoundJob::default() }],
            ..threads(vec![link("open", Some(&node), true), link("old", Some(&node), false), link("no-link", None, true)])
        };
        let items = merged(kept, bindings, true);
        let said = |id: &str| (by_id(&items, id).get("node_id").cloned(), by_id(&items, id)["terminal_pty"].as_bool());
        assert_eq!(said("open"), (Some(json!(node)), Some(true)));
        assert_eq!(said("old"), (Some(json!(node)), Some(false)));
        for id in ["no-link", "job", "plain"] {
            assert_eq!(said(id), (None, Some(false)), "{id}");
        }
    }

    /// A thread's sandbox says its thread's title; a job's (in the hub's
    /// ledger) its job and command and the thread that started it, with
    /// that thread's title and project; a sandbox boat.dev named for a
    /// thread (`pill-thr_…`) that neither knows says that thread's title.
    #[test]
    fn a_members_list_names_threads_by_title_and_jobs_by_command() {
        let mut named = std::collections::HashMap::new();
        named.insert(T2.to_owned(), ThreadFacts { title: Some("Ship the docs".into()), project: Some("prj_2".into()) });
        let bindings = MemberBindings {
            threads: vec![BoundSandbox { thread_title: Some("  Build the landing page ".into()), ..bound("sb-t", "running") }],
            jobs: vec![BoundJob { sandbox: "sb-j".into(), job: "job_1".into(), job_name: Some("cargo test -p pill-hub".into()), thread: Some(T1.into()), thread_title: Some("Fix the hub".into()), project: Some("prj_1".into()), last_active_at: Some(9) }],
            named,
        };
        let items = merged(vec![json!({ "id": "sb-t", "name": "pill-thr_sbt" }), json!({ "id": "sb-j", "name": format!("pill-{T1}") }), json!({ "id": "sb-n", "name": format!("pill-{T2}") }), json!({ "id": "sb-x", "name": "nightly-build" })], bindings, true);
        let t = by_id(&items, "sb-t");
        assert_eq!((t["kind"].as_str(), t["thread_title"].as_str()), (Some("thread"), Some("Build the landing page")), "{t}");
        assert!(t.get("job").is_none() && t.get("job_name").is_none(), "{t}");
        let j = by_id(&items, "sb-j");
        assert_eq!((j["kind"].as_str(), j["job"].as_str(), j["job_name"].as_str()), (Some("job"), Some("job_1"), Some("cargo test -p pill-hub")), "{j}");
        assert_eq!((j["thread"].as_str(), j["thread_title"].as_str(), j["project"].as_str()), (Some(T1), Some("Fix the hub"), Some("prj_1")), "{j}");
        assert_eq!(j["last_active_at"], 9, "a ledger job's sandbox says when it was last at work: {j}");
        let n = by_id(&items, "sb-n");
        assert_eq!((n["kind"].as_str(), n["thread"].as_str(), n["thread_title"].as_str(), n["project"].as_str()), (Some("job"), Some(T2), Some("Ship the docs"), Some("prj_2")), "{n}");
        let x = by_id(&items, "sb-x");
        assert_eq!((x.get("kind"), x["state"].as_str(), x.get("thread_title")), (None, Some("running"), None), "a friendly name kept as it is, no kind on no evidence: {x}");
        // Searched by its title, its command, its kind and its state.
        let page = |q: &str, items: Vec<Value>| paged(items, &SandboxesList { provider: None, list: SandboxList::Live, q: Some(q.into()), project: None, page: 1, per_page: None }, false);
        assert_eq!(page("landing", items.clone())["items"][0]["id"], "sb-t");
        assert_eq!(page("CARGO test", items.clone())["items"][0]["id"], "sb-j");
        assert_eq!(page("docs", items.clone())["items"][0]["id"], "sb-n");
        assert_eq!(page("thread", items.clone())["total"], 1, "kind thread: sb-t alone (its id names no thread)");
        assert_eq!(page("running", items)["total"], 4);
    }

    /// A sandbox is a job's on evidence alone: the hub's ledger, a name
    /// boat.dev gives for a thread (`pill-thr_…`) or a job (`pill-job-…`),
    /// or the provider's own `kind`; a plain provider's says nothing.
    #[test]
    fn a_sandbox_is_a_jobs_on_evidence_alone() {
        let ledger = MemberBindings { jobs: vec![BoundJob { sandbox: "in-ledger".into(), job: "job_9".into(), ..BoundJob::default() }], ..MemberBindings::default() };
        let items = merged(
            vec![
                json!({ "id": "plain" }),
                json!({ "id": "friendly", "name": "nightly-build" }),
                json!({ "id": "said", "kind": "job" }),
                json!({ "id": "named-job", "name": "pill-job-42" }),
                json!({ "id": "named-thread", "name": format!("pill-{T1}") }),
                json!({ "id": "not-a-thread", "name": "pill-thr_x" }),
                json!({ "id": "in-ledger" }),
            ],
            ledger,
            true,
        );
        let kind = |id: &str| by_id(&items, id)["kind"].as_str().map(str::to_owned);
        for id in ["plain", "friendly", "not-a-thread"] {
            assert_eq!(kind(id), None, "{id}");
        }
        for id in ["said", "named-job", "named-thread", "in-ledger"] {
            assert_eq!(kind(id).as_deref(), Some("job"), "{id}");
        }
        // A provider's `kind` is kept only when it says job.
        let fields = SandboxFields { live_sandboxes: true, ..SandboxFields::default() };
        let page = page_of(vec![json!({ "id": "a", "kind": "job" }), json!({ "id": "b", "kind": "vm" })], &live(None), fields);
        assert_eq!(page["items"], json!([{ "id": "a", "kind": "job" }, { "id": "b" }]));
    }

    /// The member's page says how many of the whole list run, whatever page
    /// or search is asked.
    #[test]
    fn a_members_page_counts_what_runs_in_the_whole_list() {
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: Some("nothing-matches".into()), project: None, page: 1, per_page: Some(1) };
        let page = member_page(vec![json!({ "id": "a" }), json!({ "id": "b" })], false, threads(vec![bound("c", "sleeping"), bound("d", "starting")]), &asked, true);
        assert_eq!((page["running"].as_u64(), page["total"].as_u64()), (Some(2), Some(0)), "{page}");
        assert_eq!(page["running_other"].as_u64(), Some(2), "neither a thread's nor a job's: {page}");
        // Of those running, a thread's and a job's are the hub's own: only the rest are other.
        let page = member_page(vec![json!({ "id": "t" }), json!({ "id": "j", "kind": "job" }), json!({ "id": "x" })], false, threads(vec![bound("t", "running"), bound("s", "sleeping")]), &asked, true);
        assert_eq!((page["running"].as_u64(), page["running_other"].as_u64()), (Some(3), Some(1)), "{page}");
    }

    /// A project's thread's page: each sandbox a job it may read of runs in
    /// is told its job, command, thread and title before the list is
    /// searched and paged, so `q` finds it by its job id (the member's list
    /// too); its project stays the provider's, and a sandbox no job bound
    /// says nothing more.
    #[test]
    fn a_threads_page_binds_its_jobs_before_it_is_searched() {
        const JOB: &str = "job_01JD0000000000000000000007";
        let jobs = [BoundJob { sandbox: "bx_2".into(), job: JOB.into(), job_name: Some("cargo test -p pill-hub".into()), thread: Some(T1.into()), thread_title: Some("  Fix the hub ".into()), project: Some("prj_other".into()), last_active_at: Some(9) }];
        let items = vec![json!({ "id": "bx_1", "project": "Engineering" }), json!({ "id": "bx_2", "project": "Engineering" }), json!({ "id": "bx_3", "project": "Ops" })];
        let asked = |q: Option<&str>, per_page: Option<u32>| SandboxesList { provider: None, list: SandboxList::Live, q: q.map(str::to_owned), project: Some("Engineering".into()), page: 1, per_page };
        let page = thread_page(items.clone(), &jobs, &Default::default(), &asked(None, None), false);
        assert_eq!((page["total"].as_u64(), page["pages"].as_u64()), (Some(2), Some(1)), "{page}");
        assert_eq!(by_id(page["items"].as_array().unwrap(), "bx_1"), &json!({ "id": "bx_1", "project": "Engineering" }), "no job bound: nothing more");
        assert_eq!(
            by_id(page["items"].as_array().unwrap(), "bx_2"),
            &json!({ "id": "bx_2", "project": "Engineering", "kind": "job", "job": JOB, "job_name": "cargo test -p pill-hub", "thread": T1, "thread_title": "Fix the hub" }),
            "bound, its project the provider's word, no time of the job's"
        );
        // Searched by its job: one, on a page of one.
        let found = thread_page(items.clone(), &jobs, &Default::default(), &asked(Some(JOB), Some(1)), false);
        assert_eq!((found["total"].as_u64(), found["pages"].as_u64(), found["items"][0]["id"].as_str()), (Some(1), Some(1), Some("bx_2")), "{found}");
        // Another project's sandbox is never on the page, bound or not.
        let elsewhere = thread_page(items.clone(), &[BoundJob { sandbox: "bx_3".into(), ..jobs[0].clone() }], &Default::default(), &asked(Some(JOB), None), false);
        assert_eq!(elsewhere["total"].as_u64(), Some(0), "{elsewhere}");
        // No job: a sandbox is not found by one.
        assert_eq!(thread_page(items, &[], &Default::default(), &asked(Some(JOB), None), false)["total"].as_u64(), Some(0));
        // The member's list is searched by its jobs too.
        let ledger = MemberBindings { jobs: jobs.to_vec(), ..MemberBindings::default() };
        let members = member_page(vec![json!({ "id": "bx_1" }), json!({ "id": "bx_2" })], false, ledger, &SandboxesList { project: None, ..asked(Some(JOB), None) }, true);
        assert_eq!((members["total"].as_u64(), members["items"][0]["id"].as_str()), (Some(1), Some("bx_2")), "{members}");
    }

    /// A project's thread's page keeps a provider's word of a thread (its
    /// `thread`; a `thr_` / `thr-` in its `name` or `image`, as boat.dev's
    /// `pill-thr_…` and Instabox's `pill-thr-…` name it) only for a thread
    /// the caller sees, and drops an item whose `id` names one it does not
    /// (Blaxel's `pill-thr-…`): one it does not see (a straddler across a
    /// sealed wall) is scrubbed before the page is searched, so `q` never
    /// finds it by that thread; a friendly name and a seen thread stay as
    /// they are.
    #[test]
    fn a_threads_page_scrubs_threads_it_does_not_see() {
        let (seen_t, walled_t) = (pill_proto::ThreadId::parse(T1).unwrap(), pill_proto::ThreadId::parse(T2).unwrap());
        let seen: std::collections::HashSet<_> = [seen_t.clone()].into_iter().collect();
        let (ulid1, ulid2) = (T1.trim_start_matches("thr_"), T2.trim_start_matches("thr_"));
        // Instabox's machine and Blaxel's sandbox: `pill-thr-<lowercase ULID>-<8 hex>`.
        let slug = |ulid: &str, suffix: &str| format!("pill-thr-{}-{suffix}", ulid.to_ascii_lowercase());
        let lower = format!("pill-thr_{}", ulid2.to_ascii_lowercase());
        let items = vec![
            json!({ "id": "bx_seen", "project": "Engineering", "thread": T1, "name": format!("pill-{T1}") }),
            json!({ "id": "bx_walled", "project": "Engineering", "thread": T2, "name": format!("pill-{T2}") }),
            json!({ "id": "bx_lower", "project": "Engineering", "name": lower }),
            json!({ "id": "bx_mixed", "project": "Engineering", "thread": T1, "name": format!("{T1}+{T2}") }),
            json!({ "id": "bx_cut", "project": "Engineering", "thread": "thr_x", "name": "pill-thr_01JD" }),
            json!({ "id": "bx_friendly", "project": "Engineering", "thread": "nightly", "name": "nightly-build" }),
            json!({ "id": "ib_seen", "project": "Engineering", "name": slug(ulid1, "0a1b2c3d") }),
            json!({ "id": "ib_walled", "project": "Engineering", "name": slug(ulid2, "0a1b2c3d") }),
            json!({ "id": "ib_cut", "project": "Engineering", "name": "pill-thr-01jd-0a1b2c3d" }),
            json!({ "id": slug(ulid1, "9f8e7d6c"), "project": "Engineering" }),
            json!({ "id": slug(ulid2, "5e4d3c2b"), "project": "Engineering", "name": "launch" }),
            json!({ "id": "pill-thr-01jd-7a6b5c4d", "project": "Engineering" }),
            json!({ "id": "bx_img_seen", "project": "Engineering", "image": format!("snap-thr-{}", ulid1.to_ascii_lowercase()) }),
            json!({ "id": "bx_img_walled", "project": "Engineering", "image": format!("snap-THR-{ulid2}"), "name": "nightly" }),
            json!({ "id": "bx_word", "project": "Engineering", "name": format!("thread-{}", slug(ulid1, "0a1b2c3d").trim_start_matches("pill-")) }),
            json!({ "id": "bx_thread", "project": "Engineering", "name": "thread-runner", "image": "threads/base" }),
        ];
        // A `thr` with no `_` / `-` after it is passed over; one cut short reads as unread.
        assert_eq!(thread_ids_in(&format!("thread-thr-{}-x", ulid1.to_ascii_lowercase())), (vec![seen_t.clone()], false));
        assert_eq!(thread_ids_in("thread-runner thr"), (vec![], false));
        assert_eq!(thread_ids_in("pill-thr-"), (vec![], true));
        assert_eq!(thread_ids_in(&format!("x-THR-{ulid2}_thr_{ulid1}")), (vec![walled_t.clone(), seen_t.clone()], false));
        // What the hub reads the sight of: each thread any item names, once readable.
        let named: Vec<_> = items.iter().flat_map(threads_named).collect();
        let count = |t: &pill_proto::ThreadId| named.iter().filter(|n| *n == t).count();
        assert_eq!((count(&seen_t), count(&walled_t), named.len()), (8, 7, 15), "{named:?}");
        let asked = |q: Option<&str>| SandboxesList { provider: None, list: SandboxList::Live, q: q.map(str::to_owned), project: Some("Engineering".into()), page: 1, per_page: Some(PER_PAGE_MOST) };
        let page = thread_page(items.clone(), &[], &seen, &asked(None), false);
        let all = page["items"].as_array().unwrap();
        assert_eq!(page["total"].as_u64(), Some(14), "scrubbed; dropped only where its id names an unseen thread: {page}");
        assert_eq!(by_id(all, "bx_seen"), &json!({ "id": "bx_seen", "project": "Engineering", "thread": T1, "name": format!("pill-{T1}") }), "a seen thread kept");
        assert_eq!(by_id(all, "bx_walled"), &json!({ "id": "bx_walled", "project": "Engineering" }));
        assert_eq!(by_id(all, "bx_lower"), &json!({ "id": "bx_lower", "project": "Engineering" }), "a name in any case");
        assert_eq!(by_id(all, "bx_mixed"), &json!({ "id": "bx_mixed", "project": "Engineering", "thread": T1 }), "a name saying one unseen thread among seen ones");
        assert_eq!(by_id(all, "bx_cut"), &json!({ "id": "bx_cut", "project": "Engineering" }), "fail closed: a `thr_` that reads as no id");
        assert_eq!(by_id(all, "bx_friendly"), &json!({ "id": "bx_friendly", "project": "Engineering", "name": "nightly-build" }), "a friendly name stays; a `thread` that is no id goes");
        assert_eq!(by_id(all, "ib_seen"), &json!({ "id": "ib_seen", "project": "Engineering", "name": slug(ulid1, "0a1b2c3d") }), "Instabox: a seen thread's machine name kept");
        assert_eq!(by_id(all, "ib_walled"), &json!({ "id": "ib_walled", "project": "Engineering" }), "Instabox: an unseen thread's machine name scrubbed");
        assert_eq!(by_id(all, "ib_cut"), &json!({ "id": "ib_cut", "project": "Engineering" }), "fail closed: a `thr-` that reads as no id");
        let blaxel = slug(ulid1, "9f8e7d6c");
        assert_eq!(by_id(all, &blaxel), &json!({ "id": &blaxel, "project": "Engineering" }), "Blaxel: a seen thread's sandbox kept");
        assert!(!all.iter().any(|i| i["id"].as_str().unwrap().starts_with("pill-thr-") && i["id"] != blaxel.as_str()), "Blaxel: an unseen or unread thread's sandbox dropped whole: {page}");
        assert_eq!(by_id(all, "bx_img_seen"), &json!({ "id": "bx_img_seen", "project": "Engineering", "image": format!("snap-thr-{}", ulid1.to_ascii_lowercase()) }), "a seen thread's image kept");
        assert_eq!(by_id(all, "bx_img_walled"), &json!({ "id": "bx_img_walled", "project": "Engineering", "name": "nightly" }), "an unseen thread's image scrubbed, in any case");
        assert_eq!(by_id(all, "bx_word")["name"].as_str(), Some(format!("thread-{}", slug(ulid1, "0a1b2c3d").trim_start_matches("pill-")).as_str()), "past `thread`, a seen thread");
        assert_eq!(by_id(all, "bx_thread"), &json!({ "id": "bx_thread", "project": "Engineering", "name": "thread-runner", "image": "threads/base" }), "`thread…` is no marker");
        let text = page.to_string().to_ascii_uppercase();
        assert!(!text.contains(ulid2) && !text.contains("5E4D3C2B") && !text.contains("LAUNCH"), "{text}");
        // Never found by the walled thread, in any case or form; the seen one is.
        let walled_qs = [T2.to_owned(), T2.to_ascii_lowercase(), T2[T2.len() - 10..].to_owned(), ulid2.to_owned(), ulid2.to_ascii_lowercase(), format!("thr-{}", ulid2.to_ascii_lowercase()), slug(ulid2, "0a1b2c3d"), slug(ulid2, "5e4d3c2b"), "5e4d3c2b".into(), "launch".into()];
        for q in walled_qs {
            assert_eq!(thread_page(items.clone(), &[], &seen, &asked(Some(&q)), false)["total"].as_u64(), Some(0), "{q}");
        }
        assert_eq!(thread_page(items.clone(), &[], &seen, &asked(Some(T1)), false)["total"].as_u64(), Some(2));
        let by_seen = thread_page(items.clone(), &[], &seen, &asked(Some(&ulid1.to_ascii_lowercase())), false);
        let mut ids: Vec<&str> = by_seen["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["bx_img_seen", "bx_mixed", "bx_seen", "bx_word", "ib_seen", blaxel.as_str()], "{by_seen}");
        let by_blaxel = thread_page(items.clone(), &[], &seen, &asked(Some(&blaxel)), false);
        assert_eq!((by_blaxel["total"].as_u64(), by_blaxel["items"][0]["id"].as_str()), (Some(1), Some(blaxel.as_str())), "{by_blaxel}");
        // Nothing seen: no thread of the provider's is named at all, in any form.
        let blind_page = thread_page(items, &[], &Default::default(), &asked(None), false);
        assert_eq!(blind_page["total"].as_u64(), Some(13), "{blind_page}");
        let blind = blind_page.to_string().to_ascii_lowercase();
        assert!(!blind.contains("thr_") && !blind.contains("thr-"), "{blind}");
    }

    /// A ULID that itself ends `…THR` (Crockford allows it) is read once:
    /// the `thr` at its end, before an Instabox / Blaxel `-<8 hex>` suffix,
    /// is part of the id read, not a second marker cut short, so a seen
    /// thread's sandbox is neither scrubbed nor dropped as unread. A `thr_`
    /// there naming a second ULID is still read, and a marker past the id
    /// read still fails closed.
    #[test]
    fn a_ulid_ending_in_thr_is_no_marker_cut_short() {
        let ulid = format!("01JD{}THR", "0".repeat(19));
        assert_eq!(ulid.len(), 26);
        let own = pill_proto::ThreadId::parse(&format!("thr_{ulid}")).unwrap();
        let walled = pill_proto::ThreadId::parse(T2).unwrap();
        let slug = format!("pill-thr-{}-0a1b2c3d", ulid.to_ascii_lowercase());
        assert_eq!(thread_ids_in(&slug), (vec![own.clone()], false), "{slug}");
        assert_eq!(thread_ids_in(&format!("pill-thr_{ulid}-0A1B2C3D")), (vec![own.clone()], false));
        // A `thr_` at its end naming a second ULID is read too: neither slips by.
        assert_eq!(thread_ids_in(&format!("thr_{ulid}_{}", T2.trim_start_matches("thr_"))), (vec![own.clone(), walled.clone()], false));
        // A marker past the id read, cut short, still reads as unread.
        assert_eq!(thread_ids_in(&format!("{slug}-thr-01jd")), (vec![own.clone()], true));
        // A 28-character run straddles: the ULID read ends at its `T`, so
        // the `THR` that begins inside it runs past it and fails closed
        // (`after > read_until`, not `at >= read_until`).
        let cut = pill_proto::ThreadId::parse("thr_01JD000000000000000000000T").unwrap();
        assert_eq!(thread_ids_in("thr_01JD000000000000000000000THR-0a1b2c3d"), (vec![cut], true));
        let seen: std::collections::HashSet<_> = [own.clone()].into_iter().collect();
        assert!(names_seen_alone(&slug, &seen));
        let items = vec![json!({ "id": &slug }), json!({ "id": "ib_own", "name": &slug })];
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: None, project: None, page: 1, per_page: Some(PER_PAGE_MOST) };
        let page = thread_page(items.clone(), &[], &seen, &asked, false);
        assert_eq!(page["items"], json!([{ "id": &slug }, { "id": "ib_own", "name": &slug }]), "a seen thread's sandbox kept whole: {page}");
        let blind = thread_page(items, &[], &Default::default(), &asked, false);
        assert_eq!(blind["items"], json!([{ "id": "ib_own" }]), "unseen: dropped and scrubbed as before: {blind}");
    }

    /// The job a provider says a sandbox is for is taken only as a job's
    /// id, of a provider that says whose its sandboxes are; and told to a
    /// project's thread, or found by it, only where it sees the sandbox's
    /// thread. The hub's own word of a job it may read still binds.
    #[test]
    fn a_providers_word_of_a_job_is_an_id_and_told_only_with_its_thread() {
        const JOB: &str = "job_01JD0000000000000000000007";
        const WALLED: &str = "job_01JD0000000000000000000008";
        let shown = SandboxFields { live_sandboxes: true, owning_thread: true, ..SandboxFields::default() };
        let all = vec![
            json!({ "id": "bx_seen", "thread": T1, "kind": "job", "job": JOB }),
            json!({ "id": "bx_walled", "thread": T2, "kind": "job", "job": WALLED }),
            json!({ "id": "bx_nobodys", "kind": "job", "job": WALLED }),
        ];
        let kept = kept_items(&all, false, shown);
        assert_eq!(kept, all);
        for bad in [json!(format!("{JOB} of {T2}")), json!(T2), json!("launch plan"), json!(""), json!(7), json!([JOB]), Value::Null] {
            assert_eq!(kept_items(&[json!({ "id": "bx", "job": bad })], false, shown), [json!({ "id": "bx" })], "{bad}");
        }
        let blind = SandboxFields { owning_thread: false, ..shown };
        assert_eq!(kept_items(&all[..1], false, blind), [json!({ "id": "bx_seen", "kind": "job" })]);
        assert_eq!(kept_items(&[json!({ "id": "b", "name": "base", "job": JOB })], true, shown), [json!({ "id": "b", "name": "base" })], "a warm base is no job's");

        let seen: std::collections::HashSet<_> = [pill_proto::ThreadId::parse(T1).unwrap()].into_iter().collect();
        let asked = |q: Option<&str>| SandboxesList { provider: None, list: SandboxList::Live, q: q.map(str::to_owned), project: None, page: 1, per_page: Some(PER_PAGE_MOST) };
        let page = thread_page(kept.clone(), &[], &seen, &asked(None), false);
        assert_eq!(page["items"], json!([{ "id": "bx_seen", "thread": T1, "kind": "job", "job": JOB }, { "id": "bx_walled", "kind": "job" }, { "id": "bx_nobodys", "kind": "job" }]), "{page}");
        assert_eq!(thread_page(kept.clone(), &[], &seen, &asked(Some(JOB)), false)["total"].as_u64(), Some(1));
        assert_eq!(thread_page(kept.clone(), &[], &seen, &asked(Some(WALLED)), false)["total"].as_u64(), Some(0), "nor found by it");
        let told = BoundJob { sandbox: "bx_nobodys".into(), job: JOB.into(), ..BoundJob::default() };
        let page = thread_page(kept, &[told], &seen, &asked(None), false);
        assert_eq!(by_id(page["items"].as_array().unwrap(), "bx_nobodys")["job"], JOB, "{page}");
        // The member's list says it, of a job's sandbox alone.
        let items = merged(vec![json!({ "id": "bx_1", "job": JOB }), json!({ "id": "bx_2", "job": JOB })], threads(vec![bound("bx_2", "running")]), false);
        assert_eq!((by_id(&items, "bx_1")["kind"].as_str(), by_id(&items, "bx_1")["job"].as_str()), (Some("job"), Some(JOB)));
        assert_eq!((by_id(&items, "bx_2")["kind"].as_str(), by_id(&items, "bx_2").get("job")), (Some("thread"), None));
    }

    /// What may name a thread (`id`, `name`, `image`) is read only as
    /// words: a plugin that answers one as a number, list or object (which
    /// `as_str` would pass over unread) never carries a thread past the
    /// scrub. A live list drops an item whose `id` is not words and an
    /// `image` that is not (as it does a `name`); a thread's page does the
    /// same to what reaches it.
    #[test]
    fn what_names_a_thread_is_words_or_gone() {
        let ulid2 = T2.trim_start_matches("thr_");
        let hidden = format!("pill-thr-{}-0a1b2c3d", ulid2.to_ascii_lowercase());
        let fields = SandboxFields { live_sandboxes: true, owning_thread: true, image: true, ..SandboxFields::default() };
        let all = vec![
            json!({ "id": "sb-ok", "name": "nightly", "image": "base" }),
            json!({ "id": "sb-img", "name": "n", "image": { "ref": &hidden } }),
            json!({ "id": "sb-imgs", "image": [&hidden] }),
            json!({ "id": [&hidden], "name": "launch" }),
            json!({ "id": { "slug": &hidden } }),
            json!({ "id": 7, "name": "seven" }),
        ];
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: None, project: None, page: 1, per_page: Some(PER_PAGE_MOST) };
        let page = page_of(all.clone(), &asked, fields);
        assert_eq!(page["items"], json!([{ "id": "sb-ok", "name": "nightly", "image": "base" }, { "id": "sb-img", "name": "n" }, { "id": "sb-imgs" }]), "{page}");
        // A thread's page, handed such items as they came, scrubs them the same.
        let seen: std::collections::HashSet<_> = [pill_proto::ThreadId::parse(T1).unwrap()].into_iter().collect();
        let raw = vec![
            json!({ "id": "a", "name": [&hidden], "image": { "ref": &hidden }, "thread": [T2] }),
            json!({ "id": [&hidden], "name": "launch" }),
            json!({ "id": { "slug": &hidden } }),
            json!({ "id": null, "name": "null" }),
            json!({ "name": "no-id" }),
        ];
        let thread = thread_page(raw.clone(), &[], &seen, &asked, false);
        assert_eq!(thread["items"], json!([{ "id": "a" }, { "name": "no-id" }]), "{thread}");
        let text = thread.to_string().to_ascii_uppercase();
        assert!(!text.contains(ulid2) && !text.contains("LAUNCH"), "{text}");
        for q in [hidden.as_str(), ulid2, "launch"] {
            assert_eq!(thread_page(raw.clone(), &[], &seen, &SandboxesList { q: Some(q.into()), ..asked.clone() }, false)["total"].as_u64(), Some(0), "{q}");
        }
    }

    /// Running first, then starting, then asleep; the most recently active
    /// first, then the youngest; else the provider's own order.
    #[test]
    fn a_members_list_puts_running_sandboxes_first() {
        let b = |id: &str, state: &'static str, at: i64| BoundSandbox { last_active_at: at, ..bound(id, state) };
        let items = merged(
            vec![json!({ "id": "p-old", "up_s": 900 }), json!({ "id": "p-new", "up_s": 30 }), json!({ "id": "p-same", "up_s": 900 })],
            threads(vec![b("z-sleep", "sleeping", 50), b("t-start", "starting", 10), b("t-run", "running", 100), b("t-run-older", "running", 20)]),
            true,
        );
        let order: Vec<&str> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
        assert_eq!(order, ["t-run", "t-run-older", "p-new", "p-old", "p-same", "t-start", "z-sleep"]);
    }

    /// A job's name: what it does, its setup dropped, cut short.
    #[test]
    fn a_jobs_name_is_its_command_in_a_line() {
        let name = job_name_from_command;
        assert_eq!(name("cargo nextest run -p pill-hub"), "cargo nextest run -p pill-hub");
        assert_eq!(name("#!/bin/sh\n# build it\nset -euo pipefail\nexport RUST_LOG=info\n\ncd pill\ncargo   build \t --release\n"), "cargo build --release");
        assert_eq!(name("set -e\ncd /work/pill && npm ci && npm run build"), "npm ci && npm run build");
        assert_eq!(name("cd client/app; node --test"), "node --test");
        assert_eq!(name("cd a && cd b && make"), "make");
        assert_eq!(name("cd /only/here"), "cd /only/here", "a cd alone is all it does");
        assert_eq!(name("   \n# nothing\n"), "");
        // Review 1 (#18569): one-line setup, and a shell around it.
        assert_eq!(name("set -euo pipefail; cd pill && cargo nextest run -p pill-hub"), "cargo nextest run -p pill-hub");
        assert_eq!(name("set -e && npm ci && npm run build"), "npm ci && npm run build");
        assert_eq!(name("export RUST_LOG=info && cargo test"), "cargo test");
        assert_eq!(name("cd pill && set -e && cargo build"), "cargo build");
        assert_eq!(name("bash -lc 'cd pill && cargo test'"), "cargo test");
        assert_eq!(name("sh -c \"set -e; make lint\" || echo failed"), "make lint || echo failed");
        assert_eq!(name("/bin/bash -euo pipefail -c 'export CI=1; npm test'"), "npm test");
        // Quotes keep their separators; `|` alone is a pipe, not a part.
        assert_eq!(name("echo 'a; b && c' | grep a"), "echo 'a; b && c' | grep a");
        assert_eq!(name("cargo build \\\n  --release"), "cargo build --release", "a line continued");
        assert_eq!(name("cd /tmp && curl 'https://h/?_token=abc123&x=1'"), "curl 'https://h/?_token=[redacted]&x=1'", "no link's key");
        let long = format!("echo {}", "é".repeat(200));
        let cut = name(&long);
        assert_eq!(cut.chars().count(), JOB_NAME_MOST);
        assert!(cut.ends_with('…') && cut.starts_with("echo é"), "{cut}");
    }

    /// The thread a provider's item names: its `thread`, else boat.dev's
    /// `pill-<thread id>`; never a name that only looks like one.
    #[test]
    fn a_sandbox_names_its_thread_by_field_or_boat_name() {
        assert_eq!(named_thread(&json!({ "thread": T1, "name": format!("pill-{T2}") })), Some(T1.to_owned()));
        assert_eq!(named_thread(&json!({ "name": format!("pill-{T2}") })), Some(T2.to_owned()));
        for not in [json!({ "name": "pill-thr_x" }), json!({ "name": "nightly-build" }), json!({ "thread": "thr-1" }), json!({ "name": T1 }), json!({})] {
            assert_eq!(named_thread(&not), None, "{not}");
        }
    }

    /// A thread's own list stays its project's alone: the member's
    /// enrichment never runs there, so another project's thread titles,
    /// jobs or projects are never added to what a thread reads.
    #[test]
    fn a_threads_page_is_never_enriched_with_other_projects() {
        let all = vec![json!({ "id": "sb-a", "name": format!("pill-{T1}"), "thread": T1, "project": "mine" }), json!({ "id": "sb-b", "name": format!("pill-{T2}"), "thread": T2, "project": "theirs" })];
        let fields = SandboxFields { live_sandboxes: true, owning_thread: true, ..SandboxFields::default() };
        let asked = SandboxesList { provider: None, list: SandboxList::Live, q: None, project: Some("mine".into()), page: 1, per_page: None };
        let page = page_of(all, &asked, fields);
        assert_eq!(page["items"], json!([{ "id": "sb-a", "name": format!("pill-{T1}"), "thread": T1, "project": "mine" }]));
        // The page's `projects` is the hub's to replace with the thread's own (board.rs); its items are what leak.
        let text = page["items"].to_string();
        for leak in ["theirs", T2, "thread_title", "job_name", "\"kind\""] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
    }

    fn live(q: Option<&str>) -> SandboxesList {
        SandboxesList { provider: Some(pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000000").unwrap()), list: SandboxList::Live, q: q.map(str::to_owned), project: None, page: 1, per_page: None }
    }

    #[test]
    fn a_live_page_keeps_names_and_capacity_when_reported() {
        let all = vec![json!({ "id": "sbx_1", "name": "nightly-build", "vcpu": 4, "mem_gb": 8, "ssh": "hidden" }), json!({ "id": "sbx_2", "vcpu": 2, "mem_gb": 4 })];
        let shown = SandboxFields { live_sandboxes: true, resources: true, ..SandboxFields::default() };
        let page = page_of(all.clone(), &live(None), shown);
        assert_eq!(page["items"][0], json!({ "id": "sbx_1", "name": "nightly-build", "vcpu": 4, "mem_gb": 8 }));
        assert_eq!(page["items"][1], json!({ "id": "sbx_2", "vcpu": 2, "mem_gb": 4 }));
        let bare = page_of(all.clone(), &live(None), SandboxFields { live_sandboxes: true, ..SandboxFields::default() });
        assert_eq!(bare["items"][0], json!({ "id": "sbx_1", "name": "nightly-build" }));
        let found = page_of(all, &live(Some("NIGHTLY")), shown);
        assert_eq!(found["total"], 1);
        assert_eq!(found["items"][0]["id"], "sbx_1");
        let odd = page_of(vec![json!({ "id": "sbx_3", "name": 7 }), json!({ "id": "sbx_4", "name": { "x": 1 } })], &live(None), shown);
        assert_eq!(odd["items"], json!([{ "id": "sbx_3" }, { "id": "sbx_4" }]), "a name that is not words is dropped");
    }

    /// A live sandbox's age and sizes (`up_s`, `cpu`, `vcpu`, `ram_gb`,
    /// `mem_gb`) are kept only as numbers (or null): a plugin declaring
    /// `age` / `resources` that answers one as words (a walled thread's
    /// `pill-thr-…`), a list or an object has it stripped, on a member's
    /// page and on a thread's alike. A warm list is left as it was.
    #[test]
    fn a_live_sandboxes_age_and_sizes_are_numbers_or_nothing() {
        let walled = format!("pill-{}-0a1b2c3d", T2.replace('_', "-").to_ascii_lowercase());
        let shown = SandboxFields { live_sandboxes: true, age: true, resources: true, ..SandboxFields::default() };
        let all = vec![
            json!({ "id": "sbx_1", "up_s": 60, "cpu": 2, "vcpu": 4, "ram_gb": 8.5, "mem_gb": null }),
            json!({ "id": "sbx_2", "up_s": &walled, "cpu": &walled, "vcpu": "4", "ram_gb": [8], "mem_gb": { "gb": 8 } }),
            json!({ "id": "sbx_3", "cpu": true, "mem_gb": 16 }),
        ];
        let page = page_of(all.clone(), &live(None), shown);
        assert_eq!(
            page["items"],
            json!([{ "id": "sbx_1", "up_s": 60, "cpu": 2, "vcpu": 4, "ram_gb": 8.5, "mem_gb": null }, { "id": "sbx_2" }, { "id": "sbx_3", "mem_gb": 16 }]),
            "{page}"
        );
        assert!(!page.to_string().contains("thr-"), "{page}");
        let kept = kept_items(&all, false, shown);
        let threads = thread_page(kept, &[], &Default::default(), &SandboxesList { per_page: Some(PER_PAGE_MOST), ..live(None) }, false);
        assert_eq!(threads["items"], page["items"], "a thread's page strips them too: {threads}");
        // A warm list takes none of these fields, so it is unchanged.
        let warm = kept_items(&[json!({ "id": "base-1", "name": "base", "up_s": "x", "gb": 3 })], true, shown);
        assert_eq!(warm, vec![json!({ "id": "base-1", "name": "base", "gb": 3 })]);
    }
}

// ------------------------------------------------------------ jobs

/// How long a plugin has to make a sandbox, and the sandbox to be running.
pub(crate) const CREATE_WITHIN: Duration = Duration::from_secs(300);
pub(crate) const RUNNING_WITHIN: Duration = Duration::from_secs(300);
/// One piece of the folder's archive sent: just under 1 MiB, about
/// 1.33 MiB in base64, so one piece is quick to send again when its
/// answer is lost (a plugin may take stdin to 5 MiB; `pill-sandbox-boat`
/// does). A multiple of 3 (and of 1024), so no piece's base64 but the
/// last ends in `=`, and the pieces' base64 put end to end is the whole's.
pub const UPLOAD_PIECE: usize = 1023 * 1024;
/// How often one piece is sent at most ([`upload_part`]): once, and again
/// twice after a transient failure (a lost answer, a provider busy).
pub(crate) const UPLOAD_PART_TRIES: u32 = 3;
/// How often a sandbox's `status` is asked in a row, before its command's
/// start, when each fails in a way a moment's wait may get past
/// ([`Trouble`]: a gateway's 504, `rate_limited`): once, and again twice,
/// each a moment later, within its [`RUNNING_WITHIN`], before the sandbox
/// is said broken (and a fresh one may be made, [`Came::transient_failed`]).
pub(crate) const STATUS_TRIES: u32 = 3;
/// How long the sandbox has to pack what a job brings back (`pull`) in
/// one `exec` ([`pull_pack_line`]): up to the archive's most, packed there.
const UPLOAD_WITHIN: Duration = Duration::from_secs(180);
/// How long one piece of the folder (or of its prune script) has to be
/// sent ([`upload_part`]): about 1.33 MiB of base64, quick on any working
/// sandbox, so one whose `exec` hangs is found in a minute, not three.
/// Never past the upload's own deadline ([`UploadPace::until`]).
pub(crate) const UPLOAD_PART_WITHIN: Duration = Duration::from_secs(60);
/// The least time a whole upload (the folder and its prune script) has
/// before its sandbox is said stalled ([`upload_budget`]).
const UPLOAD_BASE_WITHIN: Duration = Duration::from_secs(180);
/// What each MiB of the folder's archive adds to [`UPLOAD_BASE_WITHIN`].
const UPLOAD_PER_MIB: Duration = Duration::from_secs(4);
/// The most time a whole upload has, however large the folder (as long
/// as the most a pull may take, `SANDBOX_PULL_MOST_S`).
const UPLOAD_MOST_WITHIN: Duration = Duration::from_secs(900);
/// Transient failures sent again in all, across every piece of one upload
/// (each piece is still tried at most [`UPLOAD_PART_TRIES`] times): past
/// them the sandbox is said flaky and a fresh one may take the job
/// ([`Came::transient_failed`]), rather than every piece of a large folder
/// grinding through its own tries.
pub(crate) const UPLOAD_TOTAL_RETRIES: u32 = 6;
/// How often an upload says how far it got (on stderr): every this many
/// bytes sent, or [`UPLOAD_PROGRESS_EVERY`], whichever comes first; never
/// for a folder sent in one piece.
const UPLOAD_PROGRESS_BYTES: u64 = 4 * 1024 * 1024;
const UPLOAD_PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// How long a whole upload of `archive_bytes` has before its sandbox is
/// said stalled: [`UPLOAD_BASE_WITHIN`] and [`UPLOAD_PER_MIB`] for each
/// MiB begun, at most [`UPLOAD_MOST_WITHIN`] (55 MiB: 400 s).
fn upload_budget(archive_bytes: u64) -> Duration {
    let mib = u32::try_from(archive_bytes.div_ceil(1024 * 1024)).unwrap_or(u32::MAX);
    UPLOAD_BASE_WITHIN.saturating_add(UPLOAD_PER_MIB.saturating_mul(mib)).clamp(UPLOAD_BASE_WITHIN, UPLOAD_MOST_WITHIN)
}

/// An upload's time set in a test, by its job's id: a deadline that
/// expires in a moment, never waiting out [`UPLOAD_BASE_WITHIN`].
#[cfg(test)]
static UPLOAD_WITHIN_FOR: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());
/// Starting the command, one look at it, and stopping it.
const EXEC_WITHIN: Duration = Duration::from_secs(60);
/// The most of each stream one look reads at first: two of them in base64
/// stay well under [`OUTPUT_MOST`]. Halved for good after a look whose
/// answer came back cut (a provider's own output limit), down to
/// [`READ_LEAST`]; halved for a while after a look that failed, and grown
/// back once looks answer again.
pub const READ_MOST: usize = 1024 * 1024;
const READ_LEAST: usize = 16 * 1024;
/// Looks that fail in a row before the job is given up, at the least.
const LOOKS_FAIL_MOST: u32 = 5;
/// How long looks must have failed in a row, in the job's first waits
/// between looks ([`JobRun::look_every`]: a minute at the hub's second),
/// before the job is given up: a moment's trouble on the way to its
/// sandbox (a lost `exec` session, a provider busy unpacking another
/// folder) never ends a command that runs.
const LOOKS_FAIL_FOR: u32 = 60;
/// How long looks must have failed, set in a test by its job's id: longer
/// than a loaded machine's slow looks ever add up to.
#[cfg(test)]
static LOOKS_FAIL_WITHIN: Mutex<Vec<(String, Duration)>> = Mutex::new(Vec::new());
/// How long a job waits, in its first waits between looks (five minutes
/// at the hub's second), for a sandbox its provider says is not ready
/// mid-run (boat.dev updating it, or one restoring): longer than
/// [`LOOKS_FAIL_FOR`], as such a sandbox runs again with the command
/// still in it, yet bounded, so one that never does ends the job.
const NOT_READY_FOR: u32 = 300;
/// The longest wait between two looks at a quiet job.
const LOOK_EVERY_MOST: Duration = Duration::from_secs(5);
/// The most of a failing step's stderr said in the job's end.
const SAID_MOST: usize = 600;
/// How much longer than its job a sandbox made for it lives, where its
/// provider takes a time to live (`--ttl`): room to make it, send its
/// folder and end it. One that brings files back lives longer still
/// ([`JobRun::pull_margin`]).
const TTL_MARGIN_S: u32 = 15 * 60;
/// The exit code of a command whose folder could not be unpacked. A
/// command may exit with it on its own (`docker run` does), so the unpack
/// also leaves [`UNPACK_MARK`] in the job's files, and only that says the
/// folder is why.
pub const UNPACK_FAILED: i32 = 125;
/// The file in a job's files that says its folder could not be unpacked.
const UNPACK_MARK: &str = "unpack-failed";
/// The file in a job's files that names the signal (`TERM` or `HUP`) sent
/// to the shell that runs its command while that ran ([`start_line_inner`]).
const SIGNAL_MARK: &str = "signalled";

/// A command a sandbox job runs, as the hub runs it: in the provider's
/// sandbox, through its plugin's `exec`, never on a machine of the
/// member's.
///
/// Every provider's `exec` is short (`pill-sandbox-boat`'s is under two
/// minutes) and a heavy job is not, so the job is started on its own in the
/// sandbox (`setsid`, with its output in files) and looked at with short
/// `exec`s that read what it printed since the last look, until it wrote
/// how it exited, or is gone without saying. The folder is sent the same
/// way: its archive in base64 pieces on `exec`'s stdin, unpacked by the
/// command itself before it runs, so unpacking a large folder is not held
/// to one `exec`'s time. Only what the spec requires is used (`create`,
/// `status`, `exec`, `destroy`), and a POSIX shell with `base64`, `tar`,
/// `tail`, `head` and `setsid` in the sandbox. A macOS sandbox (BSD tools,
/// no `setsid`) runs the same lines: `base64`'s decode flag is tried
/// ([`B64_DECODE_FLAG`]), its session made with Perl's `setsid` (else its
/// own process group), and every other tool used as POSIX says.
#[derive(Clone)]
pub struct JobRun {
    pub program: PathBuf,
    pub env: Vec<(String, String)>,
    pub provider_id: String,
    pub provider: String,
    /// Whether the provider stops a sandbox on the member's word
    /// (`sandbox.stop`, its `stop_action`).
    pub stop_action: bool,
    /// The job's id: its files in the sandbox are named by it.
    pub job: String,
    pub thread: String,
    /// The thread's project, given to `create` where it takes it.
    pub project: Option<String>,
    /// The optional options the provider's `create` takes ([`CREATE_OPTIONS`]).
    pub create: Vec<String>,
    pub command: String,
    pub asked: pill_proto::JobSandbox,
    /// The folder's archive (gzipped tar), to send first.
    pub folder: Option<PathBuf>,
    /// Remove `folder` once the command's start is confirmed
    /// (`started: true`), before it is looked at: past that nothing fails
    /// over, so the archive is never sent again. Never removed on a failure
    /// before (the next provider tried is sent it). Off unless asked: the
    /// hub asks for the archives it spooled itself.
    pub remove_folder_after_start: bool,
    /// Every secret never shown in what it printed or why it ended.
    pub hidden: Vec<String>,
    /// Kept secrets the job is given as environment variables (`Job::secrets`,
    /// resolved by the hub), each under its variable's name: sent on the
    /// start's stdin into a file only the sandbox's user reads, sourced and
    /// removed right before the command runs ([`start_line`]); never in an
    /// argument or the command's own file. Each is in `hidden` too.
    pub secret_env: Vec<(String, String)>,
    /// Plain variables the job's command is given, never secret nor hidden
    /// (where in Git its folder was packed from:
    /// [`pill_proto::sandbox_jobs::PackGit::env_vars`]): set in the
    /// command's own file right before it, only where the sandbox, its
    /// provider or a secret gives it none of that name already
    /// ([`start_line_with_env`]).
    pub plain_env: Vec<(String, String)>,
    /// Set right before its start is asked, with `secret_env`: what tells
    /// a job that was never handed its secrets from one that was.
    pub start_asked: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Where its files are kept in the sandbox.
    pub state_dir: String,
    /// The first wait between looks; it grows while the job is quiet.
    pub look_every: Duration,
    /// How long its sandbox has to be running once made or woken
    /// ([`RUNNING_WITHIN`] but in tests).
    pub running_within: Duration,
    pub read_most: usize,
    /// The provider's most closed inbound mode
    /// ([`SandboxProvider::closed_inbound`]): a sandbox made for the job is
    /// made with it, where its plugin takes `--inbound`.
    pub closed_inbound: Option<String>,
    /// The template the provider's Linux sandboxes start from when a job
    /// asks for none ([`SandboxProvider::default_base`]), as its receipt
    /// has it ([`pill_proto::JobSandbox::receipt_env_on`]).
    pub default_image: Option<String>,
    /// Where the hub writes what the job brings back (`asked.pull`) as it
    /// reads it from the sandbox: on the hub, checked whole, never on a
    /// machine of the member's. None when it brings nothing back.
    pub pull_to: Option<PathBuf>,
    /// The hub's disk turn what it brings back is written under, taken
    /// right before it is (none: no turn is taken).
    pub pull_spool: Option<PullSpool>,
    /// What `create` is given beyond its base, checked against the
    /// provider's max job size ([`SandboxProvider::check_job_request`]).
    pub shape: pill_proto::JobShape,
    /// Whether the provider wakes a stopped sandbox (`resume`): a named
    /// one found stopped is woken before the job runs in it.
    pub resumes: bool,
    /// Where it notes itself in the hub's journal of the jobs it runs, so
    /// a hub that restarts while it runs reattaches to it ([`ActiveJobs`]).
    /// None: it is not noted (nothing reattaches to it).
    pub active: Option<ActiveRun>,
    /// Told the sandbox made for it that it keeps (`asked.keep`), waited
    /// on, right before its command's start is asked: never one that broke
    /// (or whose job was let go) before then, which is destroyed. None:
    /// nobody is told.
    pub on_kept: Option<KeptSink>,
}

/// A wait for a disk turn ([`PullSpool::take`]): the turn, held until let
/// go; none when the job was stopped; else why none came.
pub type PullTurnFuture = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Box<dyn Send>, Option<String>>> + Send>>;

/// How a disk turn is waited for, given the job's stop.
pub type PullTurnTake = Arc<dyn Fn(tokio::sync::watch::Receiver<bool>) -> PullTurnFuture + Send + Sync>;

/// A turn of the hub's disk for what a job brings back ([`JobRun::pull_spool`]):
/// `take` waits for one (none: the job was stopped; an error: why none
/// came), and it is put in `held`, where its job's runner lets it go once
/// what was written under it is removed from the hub.
#[derive(Clone)]
pub struct PullSpool {
    pub take: PullTurnTake,
    pub held: Arc<Mutex<Option<Box<dyn Send>>>>,
}

impl std::fmt::Debug for JobRun {
    /// What it runs and where, never a secret: the variables it is given by
    /// name alone, and how many values are hidden.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env: Vec<&str> = self.secret_env.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("JobRun")
            .field("program", &self.program)
            .field("provider", &self.provider)
            .field("job", &self.job)
            .field("thread", &self.thread)
            .field("project", &self.project)
            .field("command", &self.command)
            .field("folder", &self.folder)
            .field("secret_env", &env)
            .field("hidden", &self.hidden.len())
            .field("on_kept", &self.on_kept.is_some())
            .finish_non_exhaustive()
    }
}

impl JobRun {
    /// How long its whole upload (`archive_bytes` in all) has
    /// ([`upload_budget`]; in a test, what [`UPLOAD_WITHIN_FOR`] sets).
    fn upload_within(&self, archive_bytes: u64) -> Duration {
        #[cfg(test)]
        if let Some((_, within)) = UPLOAD_WITHIN_FOR.lock().unwrap().iter().find(|(job, _)| *job == self.job) {
            return *within;
        }
        upload_budget(archive_bytes)
    }

    /// How long its looks must have failed in a row before it is given up
    /// ([`LOOKS_FAIL_FOR`]; in a test, what [`LOOKS_FAIL_WITHIN`] sets).
    fn looks_fail_for(&self) -> Duration {
        #[cfg(test)]
        if let Some((_, within)) = LOOKS_FAIL_WITHIN.lock().unwrap().iter().find(|(job, _)| *job == self.job) {
            return *within;
        }
        self.look_every * LOOKS_FAIL_FOR
    }

    fn dir(&self) -> String {
        format!("{}/pill-job-{}", self.state_dir.trim_end_matches('/'), self.job)
    }

    /// Where the folder's base64 is put together in the sandbox.
    fn sent(&self) -> String {
        format!("{}/pill-job-{}.b64", self.state_dir.trim_end_matches('/'), self.job)
    }

    /// Where the base64 of the script that removes what an earlier folder
    /// sent held and this one does not ([`prune_script`]) is put together
    /// in the sandbox, beside the folder's.
    fn prune(&self) -> String {
        format!("{}/pill-job-{}.prune", self.state_dir.trim_end_matches('/'), self.job)
    }

    /// How much longer than its job a sandbox made for it lives for its
    /// pull, where it brings files back: the most a pull takes.
    fn pull_margin(&self) -> u32 {
        if self.asked.pull.is_some() {
            pill_proto::sandbox_jobs::SANDBOX_PULL_MOST_S
        } else {
            0
        }
    }

    /// How long its sandbox lives, where its provider takes a time to
    /// live: the `ttl_s` asked, else its timeout and a margin (and a pull's
    /// time). What `create --ttl` is given, and what a sandbox it reuses
    /// (kept, named) has its auto-stop moved to by `resume` ([`TTL_VAR`]).
    pub fn desired_ttl_s(&self) -> u32 {
        self.asked.ttl_s.unwrap_or_else(|| self.asked.timeout() + TTL_MARGIN_S + self.pull_margin())
    }

    /// Where what it brings back is packed in the sandbox: beside its
    /// files, outside the work folder it is packed from.
    fn pulled(&self) -> String {
        format!("{}.pull.tgz", self.dir())
    }

    /// The base its sandbox is asked to start from: the one the job names,
    /// else the provider's default template, where the job takes one
    /// ([`pill_proto::JobSandbox::takes_default_image`]), else `default`.
    /// Always `default` on a Mac, whose base `--os macos` says.
    pub fn effective_image(&self) -> &str {
        if self.asked.macos() {
            return pill_proto::sandbox_jobs::SANDBOX_IMAGE_DEFAULT;
        }
        self.default_image.as_deref().filter(|_| self.asked.takes_default_image()).unwrap_or_else(|| self.asked.image())
    }

    /// `create`'s arguments: its base and thread; its project where the
    /// provider takes it; its time to live where the provider takes one
    /// (`ttl_s`, else its timeout and a margin); the warm base it names
    /// (`from`); and, wherever the plugin takes them, none of the provider
    /// account's environment (`--isolated`) and the provider's most closed
    /// inbound mode (`--inbound`), so no job's sandbox holds its creator's
    /// logins or is open to all; and, unless the job keeps it,
    /// `--ephemeral`: it is destroyed as the job ends. A warm base or a
    /// time to live asked of a plugin that cannot keep it is refused, never
    /// left out: the sandbox would not be the one asked for.
    pub fn create_args(&self) -> Result<Vec<String>, String> {
        let takes = |o: &str| self.create.iter().any(|t| t == o);
        let mut args: Vec<String> = vec!["create".into(), "--image".into(), self.effective_image().into(), "--thread".into(), self.thread.clone()];
        if let Some(project) = self.project.as_ref().filter(|_| takes("project")) {
            args.extend(["--project".into(), project.clone()]);
        }
        match (self.asked.ttl_s, takes("ttl")) {
            (Some(_), false) => return Err(format!("{} sets its sandboxes no time to live (`create --ttl`), and the job asks for one (`ttl_s`)", self.provider)),
            (_, true) => args.extend(["--ttl".into(), self.desired_ttl_s().to_string()]),
            (None, false) => {}
        }
        if let Some(from) = self.asked.from.as_deref().map(str::trim) {
            if !takes("from") {
                return Err(format!("{} cannot start a sandbox from a warm base (`create --from`)", self.provider));
            }
            args.extend(["--from".into(), from.to_owned()]);
        }
        // Which job it is for, so a sandbox made as the hub stopped is found
        // by it when the hub starts again ([`PendingCreates`]).
        if takes("job") {
            args.extend(["--job".into(), self.job.clone()]);
        }
        if takes("isolated") {
            args.push("--isolated".into());
        }
        // Never for one it keeps: that one may stop and be resumed, which
        // needs the snapshots an ephemeral sandbox goes without.
        if !self.asked.keep && takes("ephemeral") {
            args.push("--ephemeral".into());
        }
        if let Some(mode) = self.closed_inbound.as_ref().filter(|_| takes("inbound")) {
            args.extend(["--inbound".into(), mode.clone()]);
        }
        // Its size and GPU, only as asked, and only of a plugin that says
        // it takes them: never left out, or the sandbox is not the one asked.
        let shape = &self.shape;
        // A macOS job's `--os macos` likewise: a plugin that does not take
        // `os` refuses it (another provider is tried), never makes Linux.
        // Linux, the default, is never said: its arguments stay as they were.
        let sized: [(&str, &str, Option<String>); 5] = [
            ("os", "--os", shape.os.clone()),
            ("size", "--size", shape.size.clone()),
            ("vcpu", "--vcpu", shape.vcpu.map(|n| n.to_string())),
            ("ram_gb", "--ram-gb", shape.ram_gb.map(|n| n.to_string())),
            ("gpu", "--gpu", shape.gpu.clone()),
        ];
        for (option, flag, value) in sized {
            if let Some(value) = value {
                if !takes(option) {
                    return Err(format!("{} takes no `{option}` for a sandbox (`create {flag}`)", self.provider));
                }
                args.extend([flag.into(), value]);
            }
        }
        Ok(args)
    }
}

/// How a sandbox job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobEnd {
    pub state: pill_proto::JobState,
    pub exit_code: Option<i32>,
    pub reason: Option<String>,
    /// It failed in a sandbox made for it before its command was started
    /// (the sandbox never ran, or its folder could not be sent): nothing of
    /// it ran, so another provider may run it ([`run_in`]). One it was to
    /// keep too: that sandbox is destroyed, and never told as the one it
    /// keeps ([`JobRun::on_kept`]). Never in a sandbox it was given (named).
    pub fail_over: bool,
    /// It ran past its timeout and was stopped: failed by the work's own
    /// length (a hung test, say), not by its sandbox.
    pub timed_out: bool,
    /// The sandbox made for it that it was to keep broke (or its job was let
    /// go) before its command's start was asked, and was destroyed
    /// ([`run_in`]). Its runner was never told the job keeps it
    /// ([`JobRun::on_kept`]), so nothing previews or runs in it.
    pub sandbox_destroyed: bool,
    /// It fails over ([`JobEnd::fail_over`]) because its sandbox did not
    /// answer before its command's start was asked, not because it refused
    /// anything: it never said it ran (`status` unanswered, or still
    /// `starting` past its time ([`JobRun::running_within`]), or too little
    /// of the job's time left to ask again),
    /// or its folder could not be sent to it in time: one piece unanswered
    /// on every try ([`UPLOAD_PART_TRIES`]), pieces sent again too often in
    /// all ([`UPLOAD_TOTAL_RETRIES`]), the upload past its own deadline
    /// ([`upload_budget`], a stalled sandbox), or too little of the job's
    /// time left to send a piece again. A fresh sandbox on the same
    /// provider may well take it, so its runner makes one, once, when no
    /// other provider can ([`run_in_reached`]): for a job that keeps its
    /// sandbox too, never for one given its sandbox (named).
    pub retry_fresh: bool,
    /// It was not given its secrets (the owner's unlock or lease of one
    /// ended while it waited), so it never ran: no failure of its sandbox's.
    pub not_given: bool,
}

impl JobEnd {
    pub(crate) fn failed(reason: String) -> JobEnd {
        JobEnd { state: pill_proto::JobState::Failed, exit_code: None, reason: Some(reason), fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }
    }

    /// It never ran, as it was not given its secrets: why.
    pub(crate) fn not_given(why: &str) -> JobEnd {
        JobEnd { not_given: true, ..JobEnd::failed(format!("It was not given its secrets, so it never ran: {why}")) }
    }

    pub(crate) fn stopped() -> JobEnd {
        JobEnd { state: pill_proto::JobState::Stopped, exit_code: None, reason: Some("Stopped".into()), fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }
    }
}

/// Why a step was let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Halt {
    Stopped,
    TimedOut,
}

/// What a job's command came to in its sandbox.
enum Came {
    /// It exited, with its code. Why, only of one that failed as a process
    /// of it ran out of memory ([`diagnose_exited_oom`]).
    Exited(i32, Option<String>),
    /// The folder sent could not be unpacked, so the command never ran.
    NotUnpacked,
    /// It failed (`why`). `transient`: its sandbox only did not answer
    /// before its command's start was asked (no refusal said so), which a
    /// fresh sandbox may get past ([`JobEnd::retry_fresh`]); never once its
    /// start was asked.
    Failed {
        why: String,
        transient: bool,
    },
    /// The hub could not read the folder's archive it was sending: its own
    /// fault, the same for every provider, so no other is tried.
    Unsent(String),
    Halted(Halt),
    /// Its command exited 0 and what it was to bring back (`pull`) could
    /// not be: the job fails.
    PullFailed(String),
}

impl Came {
    /// A failure no fresh sandbox is said to get past.
    fn failed(why: String) -> Came {
        Came::Failed { why, transient: false }
    }

    /// A sandbox that did not answer before its command's start was
    /// asked: a fresh one may ([`Came::Failed`]).
    fn transient_failed(why: String) -> Came {
        Came::Failed { why, transient: true }
    }
}

/// Waits until a job's stop is asked: never, when nothing can ask it.
pub(crate) async fn stop_asked(stop: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        if *stop.borrow_and_update() {
            return;
        }
        if stop.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// A step, let go when the job's stop is asked or its time is up.
async fn halting<T>(step: impl std::future::Future<Output = T>, stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant) -> Result<T, Halt> {
    tokio::select! {
        done = step => Ok(done),
        _ = stop_asked(stop) => Err(Halt::Stopped),
        _ = tokio::time::sleep_until(until) => Err(Halt::TimedOut),
    }
}

pub use pill_proto::sandbox_jobs::sh_quote;

/// The line that puts one piece of the folder's base64 in its own file
/// (`<sent>.p000000`, `<sent>.p000001`, ..., [`upload_part`]): written
/// whole beside it first (in a file of its own shell's, so two sends of the
/// same piece that overlap never write one file), then moved over it, so a
/// piece sent again after a lost answer replaces itself and never adds to
/// what is there.
pub fn upload_line() -> &'static str {
    "mkdir -p \"$(dirname \"$1\")\" && { cat > \"$1.tmp.$$\" && mv -f \"$1.tmp.$$\" \"$1\" || { rm -f \"$1.tmp.$$\"; exit 1; }; }"
}

/// Where piece `n` of what is sent to `to` is put ([`upload_line`]): six
/// digits, so a glob lists the pieces in order.
fn upload_part_path(to: &str, n: usize) -> String {
    format!("{to}.p{n:06}")
}

/// The glob of every piece sent to `to` ([`upload_part_path`]), quoted
/// for `sh` but the glob itself.
fn upload_parts_glob(to: &str) -> String {
    format!("{}.p[0-9][0-9][0-9][0-9][0-9][0-9]", sh_quote(to))
}

/// Sets `_pill_b64` to the flag the sandbox's `base64` decodes with: `-d`
/// (GNU, busybox, macOS 13 and later), else `-D` (a Mac's older `base64`,
/// whose `-d` is not decode). Tried on a known value, never assumed.
pub const B64_DECODE_FLAG: &str = "_pill_b64=-d; [ \"$(printf eA== | base64 -d 2>/dev/null)\" = x ] || _pill_b64=-D; ";

/// What the command runs first when a folder was sent: unpacks it into the
/// work folder (where `exec` runs), its owners the sandbox's own, drops
/// what was sent, and if it cannot, leaves [`UNPACK_MARK`] in the job's
/// files (`dir`) and ends with [`UNPACK_FAILED`].
///
/// GNU tar is told not to warn of the extended header keywords it does
/// not know (a Mac's `LIBARCHIVE.xattr.*`, one per file packed with its
/// attributes): thousands of lines no one reads, ahead of what the command
/// prints. Whatever tar it is, what it says unpacking goes to a file in
/// the job's files first and comes back without those lines, so a tar the
/// flag is unknown to (or an old node's pack, made with every attribute)
/// buries nothing either; anything else it says, an error above all, is
/// kept. A sandbox without `grep` (it is not among what a job needs,
/// [`JobRun`]) gets all tar said, unfiltered; a quiet unpack runs neither.
/// Its variables are gone before the command runs, in the same shell.
///
/// With `prune` (a kept sandbox sent a folder again, [`prune_script`]),
/// the files the folder it was sent before held and this one does not are
/// removed first, before tar, so a file that became a folder (or one that
/// became a file) unpacks cleanly: the script's base64 is decoded into the
/// job's files whole, and only then run, quietly, in the work folder.
///
/// What was sent comes either whole in one file (`sent`, `prune`) or in
/// the pieces [`upload_part`] put beside it (`.p000000`, ...), read in
/// order straight into the decode, never copied whole first but for the
/// short prune script. Sent and found in neither form, the unpack fails
/// as one that could not be unpacked, so a command never runs on a
/// folder that is missing.
fn unpack_first(dir: &str, sent: &str, prune: Option<&str>) -> String {
    let dir = dir.trim_end_matches('/');
    let m = sh_quote(&format!("{dir}/{UNPACK_MARK}"));
    let s = sh_quote(sent);
    // The pieces the hub sent ([`upload_part`]), a half-written one too:
    // dropped however the unpack goes. A folder sent whole in one file
    // (an older hub's) is dropped once unpacked, and kept for a look when
    // it could not be.
    let drop_parts = format!("rm -f {s}.p*");
    // What was sent to prune, whole or in pieces, and what it decodes to.
    let drop_prune = prune
        .map(|p| format!("rm -f {q} {q}.p* {all} {script}; ", q = sh_quote(p), all = sh_quote(&format!("{p}.all")), script = sh_quote(&format!("{dir}/prune"))))
        .unwrap_or_default();
    // Pruning that cannot be decoded or run fails the unpack (the mark
    // left, [`UNPACK_FAILED`]), so what was noted is never narrowed to a
    // folder whose stale files were not removed.
    let pruned = prune
        .map(|p| {
            let (q, all, script) = (sh_quote(p), sh_quote(&format!("{p}.all")), sh_quote(&format!("{dir}/prune")));
            format!(
                "{{ {{ if [ -f {q} ]; then base64 $_pill_b64 < {q} > {script}; elif [ -f {first} ]; then cat {parts} > {all} && base64 $_pill_b64 < {all} > {script}; else false; fi; }} && sh {script} > /dev/null 2>&1 < /dev/null; }} || \
{{ {drop_prune}{drop_parts}; : > {m}; echo 'sandbox: stale files could not be pruned before unpack' >&2; exit {UNPACK_FAILED}; }}; {drop_prune}",
                first = sh_quote(&upload_part_path(p, 0)),
                parts = upload_parts_glob(p),
            )
        })
        .unwrap_or_default();
    // Sent and found in neither form: never run on a folder missing.
    format!(
        "if [ -f {s} ] || [ -f {first} ]; then {B64_DECODE_FLAG}{pruned}_pill_tar_w=; tar --warning=no-unknown-keyword --version > /dev/null 2>&1 && _pill_tar_w=--warning=no-unknown-keyword; _pill_tar_ok=1; \
{{ if [ -f {s} ]; then base64 $_pill_b64 < {s}; else cat {parts} | base64 $_pill_b64; fi; }} | tar $_pill_tar_w -xozf - 2> {e} || _pill_tar_ok=; \
if [ -s {e} ]; then if command -v grep > /dev/null 2>&1; then grep -v {quiet} {e} >&2; else cat {e} >&2; fi; fi; rm -f {e}; \
[ -n \"$_pill_tar_ok\" ] || {{ {drop_parts}; : > {m}; echo 'sandbox: the folder could not be unpacked' >&2; exit {UNPACK_FAILED}; }}; unset _pill_tar_w _pill_tar_ok _pill_b64; rm -f {s}; {drop_parts}; \
else {drop_prune}{drop_parts}; : > {m}; echo 'sandbox: the folder could not be unpacked' >&2; exit {UNPACK_FAILED}; fi\n",
        first = sh_quote(&upload_part_path(sent, 0)),
        parts = upload_parts_glob(sent),
        e = sh_quote(&format!("{dir}/{UNPACK_SAID}")),
        quiet = sh_quote(UNKNOWN_KEYWORD_SAID),
    )
}

/// The file in a job's files that holds what tar said unpacking the
/// folder, until it is sent on to the job's stderr ([`unpack_first`]).
const UNPACK_SAID: &str = "unpack-said";

/// What GNU tar says, once per header, of an extended header keyword it
/// does not know: the lines an unpack leaves out of what the job prints.
const UNKNOWN_KEYWORD_SAID: &str = "Ignoring unknown extended header keyword";

/// The line that starts a job's command on its own, in the work folder,
/// with its output in files and its exit code written last, once whole.
/// It returns only once the command runs in a session of its own (it wrote
/// its pid there), within five seconds, so a plugin that ends its call's
/// process group as soon as the call returns, as pill does, cannot take
/// the command with it.
///
/// With `env` (a job given secrets, [`JobRun::secret_env`]), the start's
/// stdin ([`env_file`]) is written to a file in the job's own folder that
/// only the sandbox's user may read (mode 0600), sourced by the shell that
/// runs the command, and removed right before the command runs: the values
/// are never an argument (`ps`), in the command's own file, or left behind.
pub fn start_line(dir: &str, command: &str, sent: Option<&str>, env: bool) -> String {
    start_line_with_env(dir, command, sent, &[], env)
}

/// Whether `name` may be set as a variable by `sh`.
fn env_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The lines that set each of `plain_env` for a command, in its own file,
/// right before it: each only where no variable of that name is set yet
/// (by the sandbox, its provider or a secret, an empty one too), so it
/// never overrides one; and the command's own assignments, after them,
/// override them. A name `sh` cannot set, or a value holding a NUL, is
/// left out.
fn plain_exports(plain_env: &[(String, String)]) -> String {
    plain_env
        .iter()
        .filter(|(name, value)| env_name_ok(name) && !value.contains('\0'))
        .map(|(name, value)| format!("if [ -z \"${{{name}+x}}\" ]; then {name}={}; export {name}; fi\n", sh_quote(value)))
        .collect()
}

/// As [`start_line`], the command given `plain_env` first
/// ([`JobRun::plain_env`], [`plain_exports`]): in its own file, never on
/// the start's stdin, so a job given no secrets is still sent none.
pub fn start_line_with_env(dir: &str, command: &str, sent: Option<&str>, plain_env: &[(String, String)], env: bool) -> String {
    start_line_inner(dir, command, sent, None, plain_env, env)
}

/// As [`start_line_with_env`], with `prune`: where the base64 of a
/// [`prune_script`] was put in the sandbox, run before the folder is
/// unpacked ([`unpack_first`]).
///
/// Its answer also says what the sandbox was as the command started
/// ([`START_SIGNS`], [`StartBaseline`]), read before it is, so memory it
/// runs out of at once is counted too; and which cgroup it runs in is kept
/// in its files ([`NOTE_CGROUP`]).
///
/// The shell that runs the command outlives a `SIGTERM` or `SIGHUP` sent to
/// all of the job (its session, or its cgroup, as a provider that ends an
/// exec's does), so it still writes how the command ended, and which of the
/// two it was sent ([`SIGNAL_MARK`]): that job was cut short, whatever its
/// command exited with. It catches them, never ignores them: what is
/// ignored stays so in all it runs, what is caught does not. (`SIGINT` is
/// not caught: a shell started with `&` ignores it already.) Its muxer is
/// chosen first, so a job ended before that never starts its command; and
/// once the command ended, a signal marks nothing any more.
///
/// The token a provider gives every command of its sandbox (boat.dev's
/// `ASCII_TOKEN`) is let go of before anything of the job's runs, whatever
/// its plugin does of it, so the command never prints it with its
/// environment. A secret the job is given under that name is set after.
fn start_line_inner(dir: &str, command: &str, sent: Option<&str>, prune: Option<&str>, plain_env: &[(String, String)], env: bool) -> String {
    let script = format!("{}{}{command}\n", sent.map(|sent| unpack_first(dir, sent, prune)).unwrap_or_default(), plain_exports(plain_env));
    let cmd = crate::pictures::base64_encode(script.as_bytes());
    // Given secrets: the file is taken first, removed on every way out of
    // this line that starts nothing, and the shell that runs the command
    // removes it on its way out too (a trap, set before anything else it
    // does), as well as right after reading it.
    let (take, fail, trap, source, clean) = if env {
        (
            "(umask 077 && cat > \"$d/env\") || { rm -f \"$d/env\"; exit 1; }; ",
            "{ rm -f \"$d/env\"; exit 1; }",
            "trap \"rm -f \\\"$2/env\\\"\" EXIT; ",
            "if [ -f \"$2/env\" ]; then . \"$2/env\"; rm -f \"$2/env\"; fi; ",
            "rm -f \"$d/env\"; ",
        )
    } else {
        ("", "exit 1", "", "", "")
    };
    format!(
        "d={dir}; rm -rf \"$d\" && mkdir -p \"$d\" || exit 1; {take}\
{B64_DECODE_FLAG}printf %s {cmd} | base64 $_pill_b64 > \"$d/cmd\" || {fail}; \
printf %s {mux_py} > \"$d/{MUX_PY}\" && printf %s {mux_pl} > \"$d/{MUX_PL}\" || {fail}; \
{START_SIGNS}{NOTE_CGROUP}\
run='{trap}cd \"$1\" || exit 1; echo $$ > \"$2/pid\"; unset ASCII_TOKEN; {source}{PICK_MUXER}; \
trap \"echo TERM > \\\"\\$2/{SIGNAL_MARK}\\\"\" TERM; trap \"echo HUP > \\\"\\$2/{SIGNAL_MARK}\\\"\" HUP; \
{RUN_COMMAND}; _pill_x=$?; trap \":\" TERM HUP; echo \"$_pill_x\" > \"$2/exit.tmp\"; mv \"$2/exit.tmp\" \"$2/exit\"'; \
if command -v setsid > /dev/null 2>&1; then setsid sh -c \"$run\" pill-job \"$(pwd)\" \"$d\" > /dev/null 2>&1 < /dev/null & \
elif command -v perl > /dev/null 2>&1; then perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV or exit 127' sh -c \"$run\" pill-job \"$(pwd)\" \"$d\" > /dev/null 2>&1 < /dev/null & \
else (set -m 2>/dev/null; nohup sh -c \"$run\" pill-job \"$(pwd)\" \"$d\" > /dev/null 2>&1 < /dev/null &); fi; \
i=0; while [ ! -s \"$d/pid\" ] && [ $i -lt 100 ]; do if sleep 0.05 2>/dev/null; then i=$((i+1)); else sleep 1; i=$((i+20)); fi; done; \
[ -s \"$d/pid\" ] || {{ {clean}echo 'the command did not start' >&2; exit 1; }}; \
printf '{{\"started\":true,\"boot_id\":\"%s\",\"init_start\":\"%s\",\"oom_kills\":\"%s\"}}\\n' \"$_pill_boot\" \"$_pill_init\" \"$_pill_kills\"",
        dir = sh_quote(dir),
        cmd = sh_quote(&cmd),
        mux_py = sh_quote(MUX_PY_SCRIPT),
        mux_pl = sh_quote(MUX_PL_SCRIPT),
    )
}

/// Reads what tells a sandbox that restarted, or ran out of memory, from
/// one that did not, into shell variables no command is given (none is
/// exported): the kernel's boot (`_pill_boot`), when its first process
/// started (`_pill_init`, in ticks: a container restarted on a kernel that
/// did not), and how many processes were killed for want of memory
/// (`_pill_kills`): cgroup v2's count or v1's, else, in a sandbox that is a
/// whole machine (boat.dev's), its kernel's. That one's cgroup is the root
/// one, which has no count of its own and no `cgroup.type`; a container in
/// a cgroup namespace of its own sees both, so its host's count is not taken
/// for its own. One that shares its host's namespace (a privileged one, say)
/// sees the root cgroup too, and there the count is its whole host's. Each
/// is empty where it cannot be read, only ever of characters JSON takes as
/// they are, and none fails the line it is in.
const START_SIGNS: &str = r#"_pill_boot=$(cat /proc/sys/kernel/random/boot_id 2>/dev/null | tr -cd '0-9a-fA-F-'); \
_pill_init=$(sed 's/.*) //' /proc/1/stat 2>/dev/null | cut -d' ' -f20 | tr -cd '0-9'); \
_pill_kills=$({ cat /sys/fs/cgroup/memory.events || cat /sys/fs/cgroup/memory/memory.oom_control || \
{ [ -e /sys/fs/cgroup/cgroup.controllers ] && [ ! -e /sys/fs/cgroup/cgroup.type ] && cat /proc/vmstat; }; } 2>/dev/null | sed -n 's/^oom_kill //p' | tr -cd '0-9'); "#;

/// Notes in the job's files (`$d/cgroup`) the cgroup (v2) its command is
/// about to run in, as `/proc` says it, for [`diagnose_line`]: some
/// sandboxes run each exec in one of its own (boat.dev's in a systemd
/// scope), whose limits and counts are nowhere else. Not written where it
/// is the root one or cannot be read; never fails the line it is in.
const NOTE_CGROUP: &str = r#"_pill_cg=$(sed -n 's/^0:://p' /proc/self/cgroup 2>/dev/null | tr -cd '0-9A-Za-z._/@:-'); \
case "$_pill_cg" in ''|/) ;; *) { printf '%s\n' "$_pill_cg" > "$d/cgroup"; } 2>/dev/null ;; esac; "#;

/// How long the look at why a command is lost, gone or failed may take: it is
/// asked once, of a job that has failed already.
const DIAG_WITHIN: Duration = Duration::from_secs(10);

/// The most of the kernel's line about running out of memory a job says.
const OOM_LOG_MOST: usize = 120;

/// Less room than this where jobs' files are is said of a command that
/// never said how it ended: its exit may not have fit.
const LOW_DISK_KIB: u64 = 512 * 1024;

/// How much earlier than a command's start, by the kernel's clock, a line
/// of its log is to be before it is said to be of something else.
const OOM_LOG_SLACK_S: u64 = 5;

/// A sandbox up for less than this, where nothing was noted of it as its
/// command started, may have restarted since, or be as new as its job: how
/// long it has been up is said, not which.
const FRESH_UPTIME_S: u64 = 60;

/// The line that looks once at why a command is lost, gone or failed, before
/// its sandbox is let go: the signs its start read ([`START_SIGNS`]), how long
/// the sandbox has been up, how much memory it used and may use, how often
/// it could start no more processes, how much memory the machine has left,
/// whether `state_dir` (where jobs' files are) is there and has room,
/// whether the job (its files in `job_dir`) was cut short writing how it
/// ended, the kernel's last line about running out of memory, and, where
/// it ran in a systemd scope, what that last said of its end (but for what
/// it used, said after why it ended). One line of JSON, each value empty
/// where it cannot be read; plain `sh`, and never fails.
///
/// A cgroup's figures are read from the job's own first ([`NOTE_CGROUP`]:
/// only a path from the root with no `..` in it, as the command may have
/// written to that file), then the sandbox's; `own` names those that are
/// the job's own. Its count of processes killed
/// is apart (`job_oom_kills`): `oom_kills` is only ever the count its start
/// read, to be compared with it.
fn diagnose_line(state_dir: &str, job_dir: &str) -> String {
    const SIGNS: &str = r#"_pill_cg=; [ -f "$jd/cgroup" ] && _pill_cg=$(head -n 1 "$jd/cgroup" 2>/dev/null | tr -cd '0-9A-Za-z._/@:-'); \
case "$_pill_cg" in *..*|/) _pill_cg= ;; /*) ;; *) _pill_cg= ;; esac; \
_pill_num() { for _pill_f in "$@"; do _pill_v=$(cat "$_pill_f" 2>/dev/null | tr -cd '0-9'); [ -z "$_pill_v" ] || break; done; printf %s "$_pill_v"; }; \
_pill_count() { cat "$2" 2>/dev/null | sed -n "s/^$1 //p" | tr -cd '0-9'; }; \
_pill_up=$(cut -d. -f1 /proc/uptime 2>/dev/null | tr -cd '0-9'); \
_pill_job_kills=; [ -z "$_pill_cg" ] || _pill_job_kills=$(_pill_count oom_kill /sys/fs/cgroup"$_pill_cg"/memory.events); \
_pill_own=; _pill_oom=; [ -z "$_pill_cg" ] || _pill_oom=$(_pill_count oom /sys/fs/cgroup"$_pill_cg"/memory.events); \
case "$_pill_oom" in ''|0) _pill_oom=$(_pill_count oom /sys/fs/cgroup/memory.events) ;; *) _pill_own="$_pill_own oom" ;; esac; \
_pill_peak=; [ -z "$_pill_cg" ] || _pill_peak=$(_pill_num /sys/fs/cgroup"$_pill_cg"/memory.peak); \
if [ -n "$_pill_peak" ]; then _pill_own="$_pill_own mem_peak"; else _pill_peak=$(_pill_num /sys/fs/cgroup/memory.peak /sys/fs/cgroup/memory/memory.max_usage_in_bytes); fi; \
_pill_max=$(_pill_num /sys/fs/cgroup"$_pill_cg"/memory.max /sys/fs/cgroup/memory.max /sys/fs/cgroup/memory/memory.limit_in_bytes); \
_pill_pids=; _pill_pids_max=; for _pill_c in /sys/fs/cgroup"$_pill_cg" /sys/fs/cgroup /sys/fs/cgroup/pids; do \
_pill_pids=$(_pill_count max "$_pill_c/pids.events"); case "$_pill_pids" in ''|0) ;; *) _pill_pids_max=$(_pill_num "$_pill_c/pids.max"); \
[ -z "$_pill_cg" ] || [ "$_pill_c" != /sys/fs/cgroup"$_pill_cg" ] || _pill_own="$_pill_own pids_max_hits"; break ;; esac; done; \
_pill_avail=$(sed -n 's/^MemAvailable://p' /proc/meminfo 2>/dev/null | tr -cd '0-9'); \
_pill_total=$(sed -n 's/^MemTotal://p' /proc/meminfo 2>/dev/null | tr -cd '0-9'); \
_pill_there=false; [ -d "$sd" ] && _pill_there=true; \
_pill_free=$(df -kP "$sd" 2>/dev/null | awk 'NR == 2 { print $4 }' | tr -cd '0-9'); \
_pill_tmp=false; [ -e "$jd/exit.tmp" ] && _pill_tmp=true; \
_pill_log=$(dmesg 2>/dev/null | grep -iE 'out of memory|oom-kill|killed process' | tail -n 1 | LC_ALL=C tr -cd ' -~' | tr -d '"\\' | cut -c1-160); \
_pill_scope=; case "$_pill_cg" in *.scope) if command -v journalctl > /dev/null 2>&1; then \
_pill_t=; command -v timeout > /dev/null 2>&1 && _pill_t='timeout 3'; \
_pill_scope=$($_pill_t journalctl --user -u "${_pill_cg##*/}" -n 8 --no-pager -o cat 2>/dev/null | grep -v 'Consumed ' | grep -iE 'oom|kill|stop|fail|signal|timeout|terminat|deactivat|memory' | tail -n 1 | LC_ALL=C tr -cd ' -~' | tr -d '"\\' | cut -c1-160); fi ;; esac; \
printf '{"boot_id":"%s","init_start":"%s","uptime_s":"%s","oom_kills":"%s","job_oom_kills":"%s","oom":"%s","mem_peak":"%s","mem_max":"%s","pids_max_hits":"%s","pids_max":"%s","mem_avail_kib":"%s","mem_total_kib":"%s","state_dir_exists":%s,"state_dir_avail_kib":"%s","exit_tmp":%s,"dmesg_oom":"%s","scope_log":"%s","own":"%s"}\n' \
"$_pill_boot" "$_pill_init" "$_pill_up" "$_pill_kills" "$_pill_job_kills" "$_pill_oom" "$_pill_peak" "$_pill_max" "$_pill_pids" "$_pill_pids_max" "$_pill_avail" "$_pill_total" "$_pill_there" "$_pill_free" "$_pill_tmp" "$_pill_log" "$_pill_scope" "$_pill_own""#;
    format!("sd={}; jd={}; {START_SIGNS}{SIGNS}", sh_quote(state_dir), sh_quote(job_dir))
}

/// A value [`START_SIGNS`] or [`diagnose_line`] read: none where empty.
fn sign(said: &Value, key: &str) -> Option<String> {
    said[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn sign_number(said: &Value, key: &str) -> Option<u64> {
    sign(said, key)?.parse().ok()
}

/// What a sandbox was as a job's command started in it, to tell later
/// whether it restarted or ran out of memory since.
#[derive(Clone, Debug)]
struct StartBaseline {
    /// Right before its start was asked.
    started_at: tokio::time::Instant,
    boot_id: Option<String>,
    init_start: Option<String>,
    oom_kills: Option<u64>,
}

impl StartBaseline {
    fn read(started_at: tokio::time::Instant, said: &Value) -> StartBaseline {
        StartBaseline { started_at, boot_id: sign(said, "boot_id"), init_start: sign(said, "init_start"), oom_kills: sign_number(said, "oom_kills") }
    }
}

/// What [`diagnose_line`] said.
#[derive(Clone, Debug, Default)]
struct Probe {
    boot_id: Option<String>,
    init_start: Option<String>,
    uptime_s: Option<u64>,
    oom_kills: Option<u64>,
    /// As the job's own cgroup counts them, where it has one.
    job_oom_kills: Option<u64>,
    /// How many times its memory limit was reached with nothing to free.
    oom: Option<u64>,
    mem_peak: Option<u64>,
    /// Its memory limit, none where it has none.
    mem_max: Option<u64>,
    /// How many times a process could not be started for its limit on them.
    pids_max_hits: Option<u64>,
    pids_max: Option<u64>,
    /// The memory of the machine it is on, not of its cgroup.
    mem_avail_kib: Option<u64>,
    mem_total_kib: Option<u64>,
    state_dir_exists: bool,
    state_dir_avail_kib: Option<u64>,
    /// The command ended, and how was never written whole.
    exit_tmp: bool,
    dmesg_oom: Option<String>,
    /// What systemd last said of the end of the scope the job ran in.
    scope_log: Option<String>,
    /// Which figures are of the job's own cgroup, by their names here.
    own: Vec<String>,
}

impl Probe {
    /// None of an answer that is not [`diagnose_line`]'s.
    fn read(said: &Value) -> Option<Probe> {
        Some(Probe {
            state_dir_exists: said["state_dir_exists"].as_bool()?,
            boot_id: sign(said, "boot_id"),
            init_start: sign(said, "init_start"),
            uptime_s: sign_number(said, "uptime_s"),
            oom_kills: sign_number(said, "oom_kills"),
            job_oom_kills: sign_number(said, "job_oom_kills"),
            oom: sign_number(said, "oom"),
            mem_peak: sign_number(said, "mem_peak"),
            // cgroup v1 says no limit as a number near `i64::MAX`.
            mem_max: sign_number(said, "mem_max").filter(|max| *max < 1 << 50),
            pids_max_hits: sign_number(said, "pids_max_hits"),
            pids_max: sign_number(said, "pids_max"),
            mem_avail_kib: sign_number(said, "mem_avail_kib"),
            mem_total_kib: sign_number(said, "mem_total_kib"),
            state_dir_avail_kib: sign_number(said, "state_dir_avail_kib"),
            exit_tmp: said["exit_tmp"] == true,
            dmesg_oom: sign(said, "dmesg_oom"),
            scope_log: sign(said, "scope_log"),
            own: said["own"].as_str().unwrap_or_default().split_whitespace().map(str::to_owned).collect(),
        })
    }
}

/// What one look at a sandbox whose command is lost or gone gave.
#[derive(Clone, Debug)]
enum PostMortem {
    Probed(Box<Probe>),
    /// It could not be looked into: its state as its provider says it,
    /// where it does.
    Unanswered(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restart {
    Kernel,
    /// Its first process is a new one, on a kernel that did not restart.
    Container,
    /// Its first process is a new one, and whether its kernel is too cannot
    /// be told: its boot is not known on both sides.
    Either,
}

/// Both known, and not the same.
fn differ(a: Option<&String>, b: Option<&String>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a != b)
}

/// What a [`Probe`] says beside what the sandbox was as the command
/// started (`base`, none where the hub restarted since). `made`: the
/// sandbox was made for the job, so all that happened in it is the job's.
struct Compared<'a> {
    base: Option<&'a StartBaseline>,
    made: bool,
    probe: &'a Probe,
    restart: Option<Restart>,
}

impl<'a> Compared<'a> {
    fn new(base: Option<&'a StartBaseline>, made: bool, probe: &'a Probe) -> Compared<'a> {
        let restart = match base {
            Some(b) if differ(b.boot_id.as_ref(), probe.boot_id.as_ref()) => Some(Restart::Kernel),
            Some(b) if differ(b.init_start.as_ref(), probe.init_start.as_ref()) => {
                Some(if b.boot_id.is_some() && probe.boot_id.is_some() { Restart::Container } else { Restart::Either })
            }
            _ => None,
        };
        Compared { base, made, probe, restart }
    }

    fn same_boot(&self) -> bool {
        self.restart.is_none() && self.probe.boot_id.is_some() && self.base.is_some_and(|b| b.boot_id == self.probe.boot_id)
    }

    /// How many processes ran out of memory since the command started; since
    /// the kernel did, where it restarted. None where there were none, or it
    /// cannot be told. The job's own cgroup's count, never compared with
    /// the sandbox's, stands in only where that has none, in a sandbox made
    /// for the job that did not restart.
    fn kills(&self) -> Option<u64> {
        if self.probe.oom_kills.is_none() && self.made && self.restart.is_none() {
            return self.probe.job_oom_kills.filter(|n| *n > 0);
        }
        let before = match (self.restart, self.base.and_then(|b| b.oom_kills)) {
            (Some(Restart::Kernel), _) => 0,
            (_, Some(before)) => before,
            (_, None) if self.made => 0,
            (_, None) => return None,
        };
        self.probe.oom_kills?.checked_sub(before).filter(|n| *n > 0)
    }

    /// Counted as the command started and now, on the same boot, and the
    /// same: nothing was killed for want of memory since. Not said of a
    /// container that restarted, whose count may have started over.
    fn counted_none(&self) -> bool {
        self.same_boot() && self.probe.oom_kills.is_some() && self.base.is_some_and(|b| b.oom_kills == self.probe.oom_kills)
    }

    /// The kernel's line about running out of memory, unless the count says
    /// nothing did ([`Compared::counted_none`]: the line is an older one, or
    /// a driver's own), or it may be of something before this command: by
    /// the line's own time (seconds since the kernel started), or, where
    /// that cannot be placed, in a sandbox used before whose kernel has not
    /// restarted since.
    fn oom_log(&self) -> Option<String> {
        if self.counted_none() {
            return None;
        }
        let line = self.probe.dmesg_oom.as_deref()?;
        let (at, words) = match line.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            Some((at, words)) => (at.trim().split('.').next().and_then(|s| s.parse::<u64>().ok()), words.trim()),
            None => (None, line),
        };
        let earlier = match (self.base, at, self.probe.uptime_s) {
            (Some(b), Some(at), Some(up)) => at + OOM_LOG_SLACK_S < up.saturating_sub(b.started_at.elapsed().as_secs()),
            _ => !self.made && self.restart != Some(Restart::Kernel),
        };
        (!earlier && !words.is_empty()).then(|| words.chars().take(OOM_LOG_MOST).collect())
    }

    /// How it ran out of memory, a few words each; none where nothing says
    /// it did.
    fn oom_words(&self) -> Vec<String> {
        let kills = self.kills().map(|n| format!("{n} OOM kill{}", if n == 1 { "" } else { "s" }));
        kills.into_iter().chain(self.oom_log().map(|line| format!("kernel: {line}"))).collect()
    }

    fn up(&self) -> Option<String> {
        self.probe.uptime_s.map(|s| format!("up {s}s"))
    }

    /// Said after a figure the sandbox's cgroup keeps from when it was made
    /// (its peak, how often its limit was hit): in a sandbox used before,
    /// that may be of something before this command. Never after one of the
    /// job's own cgroup ([`Probe::own`]).
    fn lifetime(&self, figure: &str) -> &'static str {
        if self.made || self.probe.own.iter().any(|own| own == figure) { "" } else { " since the sandbox started" }
    }

    fn memory_words(&self) -> Option<String> {
        let mib = |bytes: u64| bytes / (1024 * 1024);
        match (self.probe.mem_peak, self.probe.mem_max) {
            (Some(peak), Some(max)) => Some(format!("peak {} of {} MiB{}", mib(peak), mib(max), self.lifetime("mem_peak"))),
            (Some(peak), None) => Some(format!("peak {} MiB{}", mib(peak), self.lifetime("mem_peak"))),
            (None, Some(max)) => Some(format!("limit {} MiB", mib(max))),
            (None, None) => None,
        }
    }

    /// How often its memory limit was hit, where something was killed for it.
    fn limit_words(&self) -> Option<String> {
        let n = self.probe.oom.filter(|n| *n > 0 && self.kills().is_some())?;
        Some(format!("memory limit hit {n} time{}{}", if n == 1 { "" } else { "s" }, self.lifetime("oom")))
    }

    /// `same boot, up 100s`.
    fn boot_words(&self) -> String {
        ["same boot".to_owned()].into_iter().chain(self.up()).collect::<Vec<_>>().join(", ")
    }

    /// Its machine's memory left, where its cgroup says nothing of its own:
    /// `memory: 1.2 of 16.0 GiB free`. `only_low`: only where little is.
    fn machine_memory_words(&self, only_low: bool) -> Option<String> {
        let (None, None, Some(avail), Some(total)) = (self.probe.mem_peak, self.probe.mem_max, self.probe.mem_avail_kib, self.probe.mem_total_kib) else {
            return None;
        };
        let low = avail < total / 10;
        let (avail, total) = (kib_words(avail), kib_words(total));
        // The unit once where it is the same.
        let avail = match (avail.split_once(' '), total.split_once(' ')) {
            (Some((n, a)), Some((_, t))) if a == t => n,
            _ => avail.as_str(),
        };
        (low || !only_low).then(|| format!("memory: {avail} of {total} free"))
    }

    fn pids_words(&self) -> Option<String> {
        self.probe.pids_max_hits.filter(|n| *n > 0)?;
        let most = self.probe.pids_max.map(|n| format!(" (max {n})")).unwrap_or_default();
        Some(format!("pids limit hit{most}{}", self.lifetime("pids_max_hits")))
    }

    /// Why its exit may never have been written: no room, or cut short.
    fn disk_words(&self) -> Option<String> {
        let free = self.probe.state_dir_avail_kib;
        if !self.probe.exit_tmp && !free.is_some_and(|kib| kib < LOW_DISK_KIB) {
            return None;
        }
        let left = self.probe.exit_tmp.then(|| "exit.tmp left".to_owned());
        let words: Vec<String> = left.into_iter().chain(free.map(|kib| format!("{} free", kib_words(kib)))).collect();
        Some(format!("disk: {}", words.join(", ")))
    }

    fn scope_words(&self) -> Option<String> {
        let line: String = self.probe.scope_log.as_deref()?.trim().chars().take(OOM_LOG_MOST).collect();
        (!line.is_empty()).then(|| format!("scope: {line}"))
    }

    /// What it says beside why the command ended, in a sandbox that did not
    /// restart: what a new boot says of its limits is not of the command.
    fn clues(&self) -> impl Iterator<Item = String> {
        self.pids_words().into_iter().chain(self.disk_words()).chain(self.scope_words())
    }

    /// `kernel rebooted, up 12s`.
    fn restarted(&self, restart: Restart) -> String {
        match (restart, self.up()) {
            (Restart::Kernel, Some(up)) => format!("kernel rebooted, {up}"),
            (Restart::Kernel, None) => "kernel rebooted".into(),
            // Its uptime is its kernel's, which did not restart.
            (Restart::Container, _) => "container restarted".into(),
            (Restart::Either, Some(up)) => format!("kernel or container, {up}"),
            (Restart::Either, None) => "kernel or container".into(),
        }
    }

    /// `(kernel rebooted, up 12s; 1 OOM kill)`, then `more`.
    fn restart_words(&self, restart: Restart, more: impl IntoIterator<Item = String>) -> String {
        in_brackets([self.restarted(restart)].into_iter().chain(self.oom_words()).chain(more))
    }
}

/// `500 MiB`, or `2.0 GiB`.
fn kib_words(kib: u64) -> String {
    match kib as f64 / 1024.0 {
        mib if mib < 1024.0 => format!("{mib:.0} MiB"),
        mib => format!("{:.1} GiB", mib / 1024.0),
    }
}

fn in_brackets(words: impl IntoIterator<Item = String>) -> String {
    format!("({})", words.into_iter().collect::<Vec<_>>().join("; "))
}

/// What a sandbox that could not be looked into became, as its provider
/// says it; none where that says nothing of the command.
fn ended_state(state: Option<&str>) -> Option<&'static str> {
    match state {
        Some("stopped") => Some("the sandbox stopped while the command ran"),
        Some("not_found") => Some("the sandbox disappeared while the command ran"),
        _ => None,
    }
}

/// Why a command's files are not in its sandbox any more, in words.
fn diagnose_lost(base: Option<&StartBaseline>, made: bool, seen: &PostMortem, state_dir: &str) -> String {
    const UNKNOWN: &str = "the sandbox lost the command (it restarted, or its files were removed)";
    let probe = match seen {
        PostMortem::Probed(probe) => probe,
        PostMortem::Unanswered(state) => return ended_state(state.as_deref()).unwrap_or(UNKNOWN).into(),
    };
    let it = Compared::new(base, made, probe);
    if let Some(restart) = it.restart {
        return format!("the sandbox restarted while the command ran {}", it.restart_words(restart, None));
    }
    if it.same_boot() {
        let free = probe.state_dir_avail_kib.map(|kib| format!(", {} free", kib_words(kib)));
        let dir = format!("{state_dir} {}{}", if probe.state_dir_exists { "present" } else { "missing" }, free.unwrap_or_default());
        return format!("the sandbox lost the command's files while still running {}", in_brackets([it.boot_words(), dir].into_iter().chain(it.oom_words())));
    }
    match (base, probe.uptime_s) {
        (None, Some(up)) if up < FRESH_UPTIME_S => format!("the sandbox lost the command (up only {up}s: it restarted, or its files were removed)"),
        _ => UNKNOWN.into(),
    }
}

/// Why a command is not running any more and never wrote its exit code, in
/// words.
fn diagnose_dead(base: Option<&StartBaseline>, made: bool, seen: &PostMortem) -> String {
    let gone = |why: &str| format!("the command is gone and never said how it ended: {why}");
    const UNKNOWN: &str = "it was killed, or ran out of memory";
    let probe = match seen {
        PostMortem::Probed(probe) => probe,
        PostMortem::Unanswered(state) => return gone(ended_state(state.as_deref()).unwrap_or(UNKNOWN)),
    };
    let it = Compared::new(base, made, probe);
    let oom = it.oom_words();
    // On a kernel that restarted, or may have, what ran out of memory since
    // is not (or may not be) the command: that ended with the kernel before.
    if !oom.is_empty() && matches!(it.restart, None | Some(Restart::Container)) {
        let container = it.restart.map(|_| "container restarted".to_owned());
        let words = ["OOM-killed".to_owned()].into_iter().chain(oom).chain(it.memory_words()).chain(it.limit_words()).chain(container).chain(it.machine_memory_words(true)).chain(it.clues());
        return gone(&format!("ran out of memory {}", in_brackets(words)));
    }
    if let Some(restart) = it.restart {
        return gone(&format!("the sandbox restarted {}", it.restart_words(restart, it.disk_words().into_iter().chain(it.scope_words()))));
    }
    if it.counted_none() {
        return gone(&format!("killed without an OOM event {}", in_brackets([it.boot_words()].into_iter().chain(it.memory_words()).chain(it.machine_memory_words(false)).chain(it.clues()))));
    }
    let words: Vec<String> = it.machine_memory_words(true).into_iter().chain(it.clues()).collect();
    if words.is_empty() {
        return gone(UNKNOWN);
    }
    gone(&format!("{UNKNOWN} {}", in_brackets(words)))
}

/// Why a job sent `signal` ([`SIGNAL_MARK`]) from outside its command was
/// cut short, in words: how the command `ended`, and what its sandbox says.
fn diagnose_signalled(base: Option<&StartBaseline>, made: bool, seen: &PostMortem, signal: &str, ended: String) -> String {
    let by = if matches!(signal, "TERM" | "HUP") { format!("SIG{signal}") } else { "a signal".into() };
    let mut words = vec![ended];
    match seen {
        PostMortem::Probed(probe) => {
            let it = Compared::new(base, made, probe);
            // As [`diagnose_dead`]: never of a kernel started since.
            if matches!(it.restart, None | Some(Restart::Container)) {
                words.extend(it.oom_words());
            }
            if let Some(restart) = it.restart {
                words.push(it.restarted(restart));
                words.extend(it.disk_words().into_iter().chain(it.scope_words()));
            } else {
                let same_boot = it.same_boot();
                words.extend(same_boot.then(|| it.boot_words()));
                words.extend(it.memory_words().into_iter().chain(it.limit_words()).chain(it.machine_memory_words(!same_boot)).chain(it.clues()));
            }
        }
        PostMortem::Unanswered(state) => words.extend(ended_state(state.as_deref()).map(str::to_owned)),
    }
    format!("the job was killed by {by} {}", in_brackets(words))
}

/// Why a command that exited with a code of its own, not 0, failed, in
/// words: only where a process ran out of memory while it ran; none of any
/// other failure, which is the command's own to say.
fn diagnose_exited_oom(base: Option<&StartBaseline>, made: bool, probe: &Probe) -> Option<String> {
    let it = Compared::new(base, made, probe);
    let oom = it.oom_words();
    // As [`diagnose_dead`]: never of a kernel started since.
    if oom.is_empty() || !matches!(it.restart, None | Some(Restart::Container)) {
        return None;
    }
    let memory = it.memory_words();
    // Its cgroup says nothing of its memory (a whole machine's): how much
    // is left, or, as what was killed has given its own back, how much
    // there is.
    let machine = if memory.is_none() { it.machine_memory_words(true).or_else(|| probe.mem_total_kib.map(|total| format!("sandbox RAM {}", kib_words(total)))) } else { None };
    let words = oom.into_iter().chain(memory).chain(it.limit_words()).chain(machine).chain(it.scope_words());
    Some(format!("a process ran out of memory while the command ran {}", in_brackets(words)))
}

/// Looks once, briefly, into a job's sandbox while it is still there
/// ([`diagnose_line`]); none where it does not answer in time. Only a stop
/// asked meanwhile fails it.
async fn probe_sandbox(run: &JobRun, id: &str, stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant) -> Result<Option<Probe>, Halt> {
    let probe = match halting(job_exec(run, id, diagnose_line(&run.state_dir, &run.dir()), None, DIAG_WITHIN, Vec::new()), stop, until).await {
        Ok(Ok(c)) if c.code == Some(0) => Probe::read(&c.out),
        Ok(_) | Err(Halt::TimedOut) => None,
        Err(Halt::Stopped) => return Err(Halt::Stopped),
    };
    // What another wrote in the sandbox: a secret in it hidden before any of
    // it is cut, one already cut short held back.
    let redacted = |line: String| Redactor::new(&run.hidden).push(line.as_bytes(), false);
    Ok(probe.map(|probe| Probe { dmesg_oom: probe.dmesg_oom.map(redacted), scope_log: probe.scope_log.map(redacted), ..probe }))
}

/// Looks once into a sandbox whose command is lost or gone
/// ([`probe_sandbox`]); where it does not answer, its provider is asked its
/// state. Never fails: only a stop asked meanwhile ends it early, as a job
/// out of time has failed for its command's sake already.
async fn post_mortem(run: &JobRun, id: &str, stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant) -> Result<PostMortem, Halt> {
    if let Some(probe) = probe_sandbox(run, id, stop, until).await? {
        return Ok(PostMortem::Probed(Box::new(probe)));
    }
    match halting(tokio::time::timeout(DIAG_WITHIN, job_sandbox_state(run, id)), stop, until).await {
        Ok(state) => Ok(PostMortem::Unanswered(state.ok().and_then(Result::ok))),
        Err(Halt::TimedOut) => Ok(PostMortem::Unanswered(None)),
        Err(halt) => Err(halt),
    }
}

/// `at_ms` in UTC, to the second: `2026-12-23T02:21:09Z`.
fn utc_second(at_ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at_ms).unwrap_or_default().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The file in a job's files its output is written to in the order it
/// printed it ([`RUN_COMMAND`]): each piece a frame of its stream's tag
/// (`O` stdout, `E` stderr), its length (4 bytes, big-endian) and its
/// bytes ([`LogDecoder`]). Where neither muxer runs, stdout and stderr go
/// to `out` and `err` as before, and there is no `log`.
const JOB_LOG: &str = "log";
/// The muxers [`RUN_COMMAND`] runs the command under, in the job's files.
const MUX_PY: &str = "mux.py";
const MUX_PL: &str = "mux.pl";

/// Chooses the muxer [`RUN_COMMAND`] runs the command under, into a
/// variable the command is not given (`_pill_mux`). Python 3 where it runs
/// with every module its muxer takes (`-I`: no `PYTHON*` variable or site
/// folder changes it); else Perl with its `POSIX`; else none. Inside
/// `run='...'`: never a single quote.
const PICK_MUXER: &str = "if command -v python3 > /dev/null 2>&1 && python3 -I -c \"import os,select,signal,struct,sys\" > /dev/null 2>&1; then _pill_mux=py; \
elif command -v perl > /dev/null 2>&1 && perl -MPOSIX -e 1 > /dev/null 2>&1; then _pill_mux=pl; else _pill_mux=; fi";

/// How the job's own shell runs its command (`$2` is the job's files):
/// under a muxer that writes what it prints to [`JOB_LOG`] as it prints
/// it, stdout and stderr in the order they came, so a run's last stdout is
/// never read before the stderr it printed first. The one [`PICK_MUXER`]
/// chose: Python's, given whether `LC_CTYPE` is set and to what, so the
/// command gets it as it was (Python's own start sets a `C` one to
/// `C.UTF-8`); or Perl's; with neither, stdout and stderr each to a file of
/// its own. A muxer exits as the command did (128 and the signal's number
/// where a signal ended it). Inside `run='...'`: never a single quote.
const RUN_COMMAND: &str = "if [ \"$_pill_mux\" = py ]; then python3 -I \"$2/mux.py\" \"$2\" \"${LC_CTYPE+1}\" \"${LC_CTYPE-}\" < /dev/null; \
elif [ \"$_pill_mux\" = pl ]; then perl \"$2/mux.pl\" \"$2\" < /dev/null; \
else sh \"$2/cmd\" > \"$2/out\" 2> \"$2/err\" < /dev/null; fi";

/// The Python muxer ([`RUN_COMMAND`]): runs `sh $1/cmd` with stdout and
/// stderr on pipes of their own and writes each piece read to `$1/log`
/// (mode 0600) as a frame ([`JOB_LOG`]). While both pipes hold bytes not
/// yet read, stderr's are read first, all that waits: what a command
/// printed on stderr before its last stdout is read before it. The one
/// order two pipes cannot keep: stdout written and then stderr right after
/// it, before the muxer read the stdout, is read stderr first.
///
/// The command's `LC_CTYPE` is put back as it was given (`$2`, `$3`). The
/// muxer itself ignores `SIGTERM`, `SIGINT` and `SIGHUP` (the command keeps
/// its own), so a job ended ([`end_line`] signals its whole session) still
/// has what its command prints while it cleans up read, never a pipe with
/// no reader, until the command ends or the session is killed. Once `sh`
/// exits, only what waits already is read: a process it left in the
/// background holding stdout or stderr open never keeps the job from
/// ending. Core modules only (as in `python3-minimal`).
const MUX_PY_SCRIPT: &str = r#"import os, select, signal, struct, sys
d = sys.argv[1]
log = os.open(d + "/log", os.O_WRONLY | os.O_CREAT | os.O_TRUNC | os.O_APPEND, 0o600)
ro, wo = os.pipe()
rerr, werr = os.pipe()
pid = os.fork()
if pid == 0:
    try:
        for name in ("SIGPIPE", "SIGXFSZ"):
            if hasattr(signal, name):
                signal.signal(getattr(signal, name), signal.SIG_DFL)
        if len(sys.argv) > 3:
            if sys.argv[2]:
                os.environ["LC_CTYPE"] = sys.argv[3]
            else:
                os.environ.pop("LC_CTYPE", None)
        os.dup2(wo, 1)
        os.dup2(werr, 2)
        os.execvp("sh", ["sh", d + "/cmd"])
    finally:
        os._exit(127)
for name in ("SIGTERM", "SIGINT", "SIGHUP"):
    signal.signal(getattr(signal, name), signal.SIG_IGN)
os.close(wo)
os.close(werr)
tag = {rerr: b"E", ro: b"O"}
live = [rerr, ro]
def put(t, b):
    m = memoryview(struct.pack(">cI", t, len(b)) + b)
    while m:
        m = m[os.write(log, m):]
def ready(t, fds):
    if not fds:
        return []
    r = select.select(fds, [], [], t)[0]
    return [f for f in fds if f in r]
def drain(f, most):
    got = 0
    while got < most:
        b = os.read(f, 32768)
        if not b:
            os.close(f)
            live.remove(f)
            break
        put(tag[f], b)
        got += len(b)
        if not ready(0, [f]):
            break
    return got
while True:
    w, st = os.waitpid(pid, os.WNOHANG)
    if w:
        break
    if not live:
        w, st = os.waitpid(pid, 0)
        break
    for f in ready(0.05, live):
        drain(f, 131072)
left = 1048576
while live and left > 0:
    r = ready(0, live)
    if not r:
        break
    for f in r:
        left -= drain(f, 131072)
os.close(log)
if os.WIFEXITED(st):
    code = os.WEXITSTATUS(st)
elif os.WIFSIGNALED(st):
    code = 128 + os.WTERMSIG(st)
else:
    code = 1
os._exit(code)
"#;

/// The Perl muxer, where there is no Python 3 ([`MUX_PY_SCRIPT`]: the same
/// frames, order, signals and end; Perl leaves `LC_CTYPE` as it is):
/// builtins and `POSIX` only (as in Debian's `perl-base`).
const MUX_PL_SCRIPT: &str = r#"use strict;
use POSIX ();
my $d = $ARGV[0];
my $log;
sysopen($log, "$d/log", POSIX::O_WRONLY() | POSIX::O_CREAT() | POSIX::O_TRUNC() | POSIX::O_APPEND(), 0600) or POSIX::_exit(1);
my ($ro, $wo, $rerr, $werr);
pipe($ro, $wo) or POSIX::_exit(1);
pipe($rerr, $werr) or POSIX::_exit(1);
my $pid = fork();
defined $pid or POSIX::_exit(1);
if (!$pid) {
    POSIX::dup2(fileno($wo), 1);
    POSIX::dup2(fileno($werr), 2);
    exec('sh', "$d/cmd");
    POSIX::_exit(127);
}
$SIG{$_} = 'IGNORE' for qw(TERM INT HUP);
close($wo);
close($werr);
my %tag = (fileno($rerr) => 'E', fileno($ro) => 'O');
my @live = ($rerr, $ro);
sub put {
    my ($t, $bytes) = @_;
    my $m = pack('CN', ord($t), length($bytes)) . $bytes;
    my $at = 0;
    while ($at < length($m)) {
        my $n = syswrite($log, $m, length($m) - $at, $at);
        if (!defined $n) { next if $! == POSIX::EINTR(); POSIX::_exit(1); }
        $at += $n;
    }
}
sub ready {
    my ($t, @fhs) = @_;
    return () unless @fhs;
    my $v = '';
    vec($v, fileno($_), 1) = 1 for @fhs;
    my $r = $v;
    my $n = select($r, undef, undef, $t);
    return () if !defined($n) || $n <= 0;
    return grep { vec($r, fileno($_), 1) } @fhs;
}
sub drain {
    my ($fh, $most) = @_;
    my $got = 0;
    while ($got < $most) {
        my $buf;
        my $n = sysread($fh, $buf, 32768);
        if (!defined $n) { next if $! == POSIX::EINTR(); $n = 0; }
        if ($n == 0) {
            my $f = fileno($fh);
            @live = grep { fileno($_) != $f } @live;
            close($fh);
            last;
        }
        put($tag{fileno($fh)}, $buf);
        $got += $n;
        last unless ready(0, $fh);
    }
    return $got;
}
my $st;
while (1) {
    my $w = waitpid($pid, POSIX::WNOHANG());
    if ($w == $pid) { $st = $?; last; }
    if ($w < 0) { $st = 1 << 8; last; }
    if (!@live) { waitpid($pid, 0); $st = $?; last; }
    drain($_, 131072) for ready(0.05, @live);
}
my $left = 1048576;
while (@live && $left > 0) {
    my @r = ready(0, @live);
    last unless @r;
    $left -= drain($_, 131072) for @r;
}
close($log);
my $code = POSIX::WIFEXITED($st) ? POSIX::WEXITSTATUS($st) : POSIX::WIFSIGNALED($st) ? 128 + POSIX::WTERMSIG($st) : 1;
POSIX::_exit($code);
"#;

/// What a job given secrets is sent on its start's stdin: a line that
/// exports each, quoted for `sh` ([`start_line`] sources it). Its names are
/// checked environment names (`validate_env_secrets`), its values hold no
/// NUL; a value of several lines stays whole inside its quotes.
pub fn env_file(env: &[(String, String)]) -> Vec<u8> {
    env.iter().map(|(name, value)| format!("export {name}={}\n", sh_quote(value))).collect::<String>().into_bytes()
}

/// The line that looks at a job: whether it wrote how it exited (looked at
/// first, so what is read after it is whole), whether that is because its
/// folder could not be unpacked ([`UNPACK_MARK`]), whether it is gone
/// without saying (killed, out of memory: its session leader is not there,
/// or is a zombie no one reaps, as where the sandbox's first process is no
/// init, and no exit was written), the signal it was cut short by, empty
/// where none ([`SIGNAL_MARK`]; `?` where its file does not name one, as on
/// a full disk), and what it printed past `out` and
/// `err` bytes, at most `most` of each, in base64. A zombie is told by
/// `/proc` where there is one (Linux), so `ps` (not in every image, and
/// slow in a busy one) runs only where there is none.
pub fn look_line(dir: &str, out: u64, err: u64, most: usize) -> String {
    look_line_with_log(dir, 0, out, err, most)
}

/// As [`look_line`], reading the job's [`JOB_LOG`] past `log` bytes (at
/// most `most`) where its command runs under a muxer, as `"log"`, with
/// `"out"` and `"err"` empty; else `out` and `err` as before, `"log"` empty.
pub fn look_line_with_log(dir: &str, log: u64, out: u64, err: u64, most: usize) -> String {
    format!(
        "d={dir}; [ -d \"$d\" ] || {{ echo '{{\"lost\":true}}'; exit 0; }}; \
done=false; dead=false; x=; if [ -f \"$d/exit\" ]; then done=true; x=$(cat \"$d/exit\"); else \
p=$(cat \"$d/pid\" 2>/dev/null); if [ -n \"$p\" ] && {{ ! kill -0 \"$p\" 2>/dev/null || \
if [ -r \"/proc/$p/stat\" ]; then [ \"$(sed 's/.*) //' \"/proc/$p/stat\" 2>/dev/null | cut -c1)\" = Z ]; else [ \"$(ps -o stat= -p \"$p\" 2>/dev/null | cut -c1)\" = Z ]; fi; }}; then \
if [ -f \"$d/exit\" ]; then done=true; x=$(cat \"$d/exit\"); else dead=true; fi; fi; fi; \
u=false; [ -f \"$d/{UNPACK_MARK}\" ] && u=true; \
s=; [ -e \"$d/{SIGNAL_MARK}\" ] && {{ {{ read -r s < \"$d/{SIGNAL_MARK}\"; }} 2>/dev/null; case \"$s\" in TERM|HUP) ;; *) s=?;; esac; }}; \
l=; o=; e=; if [ -f \"$d/{JOB_LOG}\" ]; then \
l=$(tail -c +{l} \"$d/{JOB_LOG}\" 2>/dev/null | head -c {most} | base64 | tr -d '\\n\\r'); else \
o=$(tail -c +{o} \"$d/out\" 2>/dev/null | head -c {most} | base64 | tr -d '\\n\\r'); \
e=$(tail -c +{e} \"$d/err\" 2>/dev/null | head -c {most} | base64 | tr -d '\\n\\r'); fi; \
printf '{{\"done\":%s,\"dead\":%s,\"unpack_failed\":%s,\"signalled\":\"%s\",\"exit\":\"%s\",\"log\":\"%s\",\"out\":\"%s\",\"err\":\"%s\"}}\\n' \"$done\" \"$dead\" \"$u\" \"$s\" \"$x\" \"$l\" \"$o\" \"$e\"",
        dir = sh_quote(dir),
        l = log + 1,
        o = out + 1,
        e = err + 1,
    )
}

/// Ends job `job`'s command in sandbox `id` and all it started, and drops
/// its files ([`end_line`], under `state_dir`), best effort: what a hub
/// that restarted could not reattach to, in a sandbox that outlives it.
pub async fn end_left_job(program: &Path, env: &[(String, String)], id: &str, state_dir: &str, job: &str) {
    let dir = format!("{}/pill-job-{job}", state_dir.trim_end_matches('/'));
    let _ = call_env(program, &["exec", "--", id, "sh", "-c", end_line(&dir).as_str()], env, &timed(EXEC_WITHIN), EXEC_WITHIN, None).await;
}

/// The line that ends a job's command and all it started (its own
/// session), and drops its files. Harmless when it never started.
pub fn end_line(dir: &str) -> String {
    format!(
        "d={dir}; p=$(cat \"$d/pid\" 2>/dev/null); \
if [ -n \"$p\" ]; then kill -TERM -\"$p\" 2>/dev/null || kill -TERM \"$p\" 2>/dev/null; sleep 1; kill -KILL -\"$p\" 2>/dev/null || kill -KILL \"$p\" 2>/dev/null; fi; \
rm -rf \"$d\" \"$d.b64\" \"$d.prune\" \"$d.prune.all\" \"$d.pull.tgz\"; rm -f \"$d.b64\".p* \"$d.prune\".p*; echo '{{}}'",
        dir = sh_quote(dir),
    )
}

/// What a job printed, redacted before it is shown: a secret split over
/// two looks is held back until it is whole, never shown in part.
///
/// Only what may still be the start of a secret is held back, as printed;
/// all before it is redacted and shown at once. So a job's output arrives
/// as it prints it however long the secrets it hides are: holding back a
/// stream's last bytes as many as its longest secret, whatever they were,
/// left a job that printed less than a long kept key (a few `STEP ... exit`
/// lines) showing nothing at all until it exited. And a shorter secret that
/// begins a longer one is never replaced while the longer may still be
/// printed whole, so the longer one's end is never shown.
///
/// Whatever its secrets, and with none at all, every key a Pill link
/// carries and a sandbox's own token are cut from it too
/// ([`pill_proto::link_tokens::redact`]). These are known by what stands
/// before them, so a word that may hold one is held back until it ends
/// ([`pill_proto::link_tokens::settled`]), and no other: a line with none,
/// or a prompt or a progress bar with no line's end, is shown at once.
pub struct Redactor {
    hidden: Vec<Vec<u8>>,
    held: Vec<u8>,
    /// The end of the last word shown, as it was shown (never a byte of a
    /// secret), at most [`SHOWN_LAST_MOST`]: what comes next may go on from
    /// it.
    shown_last: String,
    /// The key that was cut before its end, longer than is held back (or as
    /// the hub stopped): what is left of it is dropped as it comes.
    in_key: Option<OpenKey>,
}

/// The most of a word that may hold a link's key, or a sandbox's own token,
/// a [`Redactor`] holds back: longer than any of them, and little enough
/// that a stream with no space in it (JSON on one line) is still shown as it
/// comes, never gathered in memory.
const KEY_HELD_MOST: usize = 8 * 1024;
/// How much of the last word shown a [`Redactor`] keeps: longer than what
/// stands before a key, whose end alone is let through as a word's.
const SHOWN_LAST_MOST: usize = 64;
/// How many places a [`Redactor`] that holds back too much looks for one no
/// key goes through.
const PARTS_TRIED: usize = 8;

/// How much of the line it was in is read of what a stream showed before
/// ([`Redactor::go_on`]).
const SHOWN_LINE_MOST: usize = 4096;

impl Redactor {
    pub fn new(hidden: &[String]) -> Redactor {
        let mut hidden: Vec<Vec<u8>> = hidden.iter().filter(|s| !s.is_empty()).map(|s| s.as_bytes().to_vec()).collect();
        // The longest first: one that begins another never leaves its end.
        hidden.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Redactor { hidden, held: Vec::new(), shown_last: String::new(), in_key: None }
    }

    /// Where the earliest secret that may still be printed whole would
    /// begin: the longest end of what is held that begins a secret and is
    /// not all of it (a whole shorter one that begins a longer one counts).
    /// The end of what is held when none does.
    fn may_begin_a_secret(&self) -> usize {
        let held = &self.held;
        self.hidden
            .iter()
            .filter_map(|secret| {
                let from = held.len().saturating_sub(secret.len() - 1);
                (from..held.len()).find(|&at| secret.starts_with(&held[at..]))
            })
            .min()
            .unwrap_or(held.len())
    }

    /// `cut`, moved back to the start of any secret printed whole that it
    /// would cut through, until none.
    fn not_through_a_secret(&self, mut cut: usize) -> usize {
        loop {
            let through = self.hidden.iter().find_map(|secret| (cut.saturating_sub(secret.len() - 1)..cut).find(|&at| self.held[at..].starts_with(secret)));
            match through {
                Some(at) => cut = at,
                None => return cut,
            }
        }
    }

    /// `cut`, moved back until it goes through no character, no secret and
    /// no word that may still hold a key.
    fn settled_at(&self, mut cut: usize) -> usize {
        loop {
            // Never through a character.
            let whole = match std::str::from_utf8(&self.held[..cut]) {
                Err(err) if err.error_len().is_none() => err.valid_up_to(),
                _ => cut,
            };
            // Read with what was shown before it, which is shown already.
            let read = [self.shown_last.as_bytes(), &self.held[..whole]].concat();
            let settled = link_tokens::settled(&read).saturating_sub(self.shown_last.len());
            let at = self.not_through_a_secret(settled);
            if at == cut {
                return cut;
            }
            cut = at;
        }
    }

    /// Where to part a word too long to hold back, `held[from..to]`: where
    /// no key goes through it as it stands, up to half of
    /// [`KEY_HELD_MOST`] before its end, so one that starts late in it is
    /// still read whole. All of it where there is no such place.
    fn parted_at(&self, from: usize, to: usize) -> usize {
        let after = |before: &str, from: usize, to: usize| link_tokens::redact_after(before, &String::from_utf8_lossy(&self.held[from..to]), &self.hidden);
        let whole = after(&self.shown_last, 0, to);
        let first = to - KEY_HELD_MOST / 2;
        std::iter::once(first)
            .chain((first..to).filter(|&at| b"&#\"'`<>\\;)|".contains(&self.held[at])).map(|at| at + 1))
            .map(|at| self.not_through_a_secret(char_start(&self.held, at)))
            .filter(|&at| at > from)
            .take(PARTS_TRIED)
            .find(|&at| after(&self.shown_last, 0, at) + &after("", at, to) == whole)
            .unwrap_or(to)
    }

    /// The first `to` bytes held, let go of, as they are shown: every secret
    /// and every key in them cut, each looked for in what was printed and
    /// after what was shown before it.
    fn let_go(&mut self, to: usize) -> String {
        let rest = self.held.split_off(to);
        let bytes = std::mem::replace(&mut self.held, rest);
        let shown = link_tokens::redact_after(&self.shown_last, &String::from_utf8_lossy(&bytes), &self.hidden);
        let mut last = std::mem::take(&mut self.shown_last) + &shown;
        let word = last.rfind(|c: char| c.is_ascii_whitespace()).map_or(0, |at| at + 1);
        last.drain(..crate::job_output::ceil_char(&last, word.max(last.len().saturating_sub(SHOWN_LAST_MOST))));
        self.shown_last = last;
        shown
    }

    /// Drops what is left of the key it is in; whether all of it is gone. A
    /// secret that begins in the key goes with it, whole.
    fn past_the_key(&mut self, last: bool) -> bool {
        let Some(mut key) = self.in_key.take() else { return true };
        // What may begin a secret waits, as ever.
        let to = if last { self.held.len() } else { self.not_through_a_secret(self.may_begin_a_secret()) };
        // Each byte of no character is one still.
        let more: String = self.held[..to].utf8_chunks().flat_map(|c| [c.valid().to_owned(), "?".repeat(c.invalid().len())]).collect();
        let ended = key.ends_in(&more);
        let mut end = ended.unwrap_or(to);
        while let Some(past) = self.hidden.iter().find_map(|secret| (end.saturating_sub(secret.len() - 1)..end).find(|&at| self.held[at..to].starts_with(secret)).map(|at| at + secret.len())) {
            end = past;
        }
        self.held.drain(..end);
        if ended.is_none() && !last {
            self.in_key = Some(key);
        }
        self.in_key.is_none()
    }

    /// Goes on after `shown`, the end of what its stream showed before (cut
    /// itself): a name that ends it, or a key it was cut inside of, is taken
    /// up where it was left.
    pub(crate) fn go_on(&mut self, shown: &str) {
        let line = shown.rfind(['\n', '\r']).map_or(0, |at| at + 1).max(shown.len().saturating_sub(SHOWN_LINE_MOST));
        let line = &shown[crate::job_output::ceil_char(shown, line)..];
        self.in_key = OpenKey::after(line);
        self.shown_last.clear();
        if self.in_key.is_none() {
            let word = line.rfind(|c: char| c.is_ascii_whitespace()).map_or(0, |at| at + 1);
            // From where a key may be on its way, or its last word.
            let from = word.min(link_tokens::settled(line.as_bytes()));
            self.shown_last.push_str(&line[from..]);
        }
    }

    /// All it holds, shown now, for a hub that stops with its job still
    /// printing and nowhere to read it again: a key or a secret that is not
    /// all there is cut, as far as it came.
    pub(crate) fn unfinished(&mut self) -> String {
        if self.in_key.is_some() || self.held.is_empty() {
            self.held.clear();
            return String::new();
        }
        let to = self.not_through_a_secret(self.may_begin_a_secret());
        let mut shown = link_tokens::redact_unfinished(&self.shown_last, &String::from_utf8_lossy(&self.held[..to]), &self.hidden);
        if to < self.held.len() && !shown.ends_with(link_tokens::HIDDEN) {
            shown.push_str(link_tokens::HIDDEN);
        }
        self.held.clear();
        let all = std::mem::take(&mut self.shown_last) + &shown;
        self.go_on(&all);
        shown
    }

    /// How many bytes it holds back, not shown yet: what may still begin a
    /// secret or hold a key, or a character not whole. Never kept anywhere
    /// but here: a hub that restarts reads them again from where they were
    /// printed.
    pub fn held_len(&self) -> usize {
        self.held.len()
    }

    /// What can be shown of what was printed so far; `last` gives the rest.
    pub fn push(&mut self, bytes: &[u8], last: bool) -> String {
        self.held.extend_from_slice(bytes);
        if !self.past_the_key(last) {
            return String::new();
        }
        let mut cut = self.held.len();
        if !last {
            // Never past what may begin a secret.
            let most = self.not_through_a_secret(self.may_begin_a_secret());
            cut = self.settled_at(most);
            if most - cut > KEY_HELD_MOST {
                cut = self.parted_at(cut, most);
                // No place to part it: one key, cut now, the rest of it to
                // be dropped, or a word that holds none.
                let open = if cut == most { OpenKey::at_end(&(self.shown_last.clone() + &String::from_utf8_lossy(&self.held[..cut]))) } else { None };
                let shown = self.let_go(cut);
                // Parted inside a word: what comes next starts one.
                self.shown_last.clear();
                self.in_key = open;
                return shown;
            }
        }
        self.let_go(cut)
    }
}

/// `at`, moved back to where the character of `bytes` it stands in starts.
fn char_start(bytes: &[u8], at: usize) -> usize {
    (at.saturating_sub(3)..=at).rev().find(|&at| bytes.get(at).is_none_or(|b| b & 0xc0 != 0x80)).unwrap_or(at)
}

/// The length of a [`JOB_LOG`] frame's header: its tag and its length.
const LOG_HEADER: usize = 5;

/// Reads a job's [`JOB_LOG`] as it is looked at, in pieces cut anywhere
/// (inside a frame's header too), giving each frame's bytes to its stream
/// in the order the job printed them. Holds at most a header, whatever the
/// size of a frame.
#[derive(Debug)]
pub struct LogDecoder {
    state: LogState,
}

#[derive(Debug)]
enum LogState {
    Header { buf: [u8; LOG_HEADER], filled: usize },
    Payload { stream: pill_proto::wire::JobStream, remaining: usize },
    /// A frame that is none ([`LogBroken`]): all after it is stdout.
    Broken,
}

/// A [`JOB_LOG`] frame's tag that names no stream, `at` bytes into the log:
/// it and all after it were given as stdout, never dropped.
#[derive(Debug, PartialEq, Eq)]
pub struct LogBroken {
    pub at: u64,
}

impl Default for LogDecoder {
    fn default() -> LogDecoder {
        LogDecoder { state: LogState::Header { buf: [0; LOG_HEADER], filled: 0 } }
    }
}

impl LogDecoder {
    /// Where it stands, to read the log on from here after a restart
    /// ([`ReadFrom`]): a header's bytes read so far (a tag and a length,
    /// never what a job printed), or how much of a frame's bytes are left
    /// and whose.
    pub fn resume_point(&self) -> LogResume {
        match &self.state {
            LogState::Header { buf, filled } => LogResume::Header { head: buf[..*filled].to_vec() },
            LogState::Payload { stream, remaining } => LogResume::Payload { stderr: *stream == pill_proto::wire::JobStream::Stderr, remaining: *remaining as u64 },
            LogState::Broken => LogResume::Broken,
        }
    }

    /// A decoder standing where [`LogDecoder::resume_point`] said. A point
    /// that cannot be (a header longer than one) starts at a frame's start.
    pub fn resumed(at: &LogResume) -> LogDecoder {
        let state = match at {
            LogResume::Header { head } if head.len() < LOG_HEADER => {
                let mut buf = [0; LOG_HEADER];
                buf[..head.len()].copy_from_slice(head);
                LogState::Header { buf, filled: head.len() }
            }
            LogResume::Header { .. } => LogState::Header { buf: [0; LOG_HEADER], filled: 0 },
            LogResume::Payload { remaining: 0, .. } => LogState::Header { buf: [0; LOG_HEADER], filled: 0 },
            LogResume::Payload { stderr, remaining } => LogState::Payload {
                stream: if *stderr { pill_proto::wire::JobStream::Stderr } else { pill_proto::wire::JobStream::Stdout },
                remaining: usize::try_from(*remaining).unwrap_or(usize::MAX),
            },
            LogResume::Broken => LogState::Broken,
        };
        LogDecoder { state }
    }

    /// As [`LogDecoder::feed`], a stream's pieces in a row given as one:
    /// frames of one stream read in one look are shown as one piece, never
    /// one per frame. All is given before it returns, a broken log's too.
    pub fn feed_coalesced(&mut self, at: u64, bytes: &[u8], mut f: impl FnMut(pill_proto::wire::JobStream, &[u8])) -> Result<(), LogBroken> {
        let mut pending: Option<(pill_proto::wire::JobStream, Vec<u8>)> = None;
        let fed = self.feed(at, bytes, |stream, piece| {
            if let Some((s, held)) = pending.as_mut() {
                if *s == stream {
                    held.extend_from_slice(piece);
                    return;
                }
            }
            if let Some((s, held)) = pending.replace((stream, piece.to_vec())) {
                f(s, &held);
            }
        });
        if let Some((s, held)) = pending {
            f(s, &held);
        }
        fed
    }

    /// `bytes`, the log's next, given to `f` by stream as whole frames' and
    /// frames' parts; `at`, where in the log they start. A tag that names
    /// no stream is said once, and it and all after it are stdout.
    pub fn feed(&mut self, mut at: u64, mut bytes: &[u8], mut f: impl FnMut(pill_proto::wire::JobStream, &[u8])) -> Result<(), LogBroken> {
        use pill_proto::wire::JobStream;
        while !bytes.is_empty() {
            match &mut self.state {
                LogState::Header { buf, filled } => {
                    let take = (LOG_HEADER - *filled).min(bytes.len());
                    buf[*filled..*filled + take].copy_from_slice(&bytes[..take]);
                    *filled += take;
                    bytes = &bytes[take..];
                    if *filled < LOG_HEADER {
                        return Ok(());
                    }
                    let stream = match buf[0] {
                        b'O' => JobStream::Stdout,
                        b'E' => JobStream::Stderr,
                        _ => {
                            let header = *buf;
                            self.state = LogState::Broken;
                            f(JobStream::Stdout, &header);
                            if !bytes.is_empty() {
                                f(JobStream::Stdout, bytes);
                            }
                            return Err(LogBroken { at: at + take as u64 - LOG_HEADER as u64 });
                        }
                    };
                    let remaining = u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) as usize;
                    at += take as u64;
                    self.state = if remaining == 0 { LogState::Header { buf: [0; LOG_HEADER], filled: 0 } } else { LogState::Payload { stream, remaining } };
                }
                LogState::Payload { stream, remaining } => {
                    let take = (*remaining).min(bytes.len());
                    f(*stream, &bytes[..take]);
                    *remaining -= take;
                    bytes = &bytes[take..];
                    at += take as u64;
                    if *remaining == 0 {
                        self.state = LogState::Header { buf: [0; LOG_HEADER], filled: 0 };
                    }
                }
                LogState::Broken => {
                    f(JobStream::Stdout, bytes);
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// Where a [`LogDecoder`] stands in a job's log ([`LogDecoder::resume_point`]):
/// at a header, with its bytes read so far (a stream's tag and a length:
/// nothing the job printed); in a frame, with how many of its bytes are
/// left and whose; or past a frame that was none (all after it stdout).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum LogResume {
    Header {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        head: Vec<u8>,
    },
    Payload {
        stderr: bool,
        remaining: u64,
    },
    Broken,
}

impl Default for LogResume {
    fn default() -> LogResume {
        LogResume::Header { head: Vec::new() }
    }
}

/// Where a running job's output is read on from after the hub restarts,
/// such that nothing shown is shown again and nothing held back is lost.
/// Never a byte of what it printed: what the [`Redactor`]s held back (the
/// start of a secret maybe, split over the restart) is read again from the
/// sandbox, never kept on the hub's disk.
///
/// Its log ([`JOB_LOG`]): read again from `log_at` with its decoder where
/// it stood there (`log_state`: never inside a header misread as one, since
/// a look may end anywhere), the first `log_skip_out` bytes of stdout and
/// `log_skip_err` of stderr from there skipped (shown already). A job with
/// no log (no muxer, or from before one): read again from `out_at` and
/// `err_at`, past what each stream showed.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReadFrom {
    #[serde(default)]
    pub log_at: u64,
    #[serde(default)]
    pub log_state: LogResume,
    #[serde(default)]
    pub log_skip_out: u64,
    #[serde(default)]
    pub log_skip_err: u64,
    #[serde(default)]
    pub out_at: u64,
    #[serde(default)]
    pub err_at: u64,
}

/// A place in a job's log a restart may read again from: where, the
/// decoder there, and how many bytes of each stream it had given out
/// (from where this hub began reading) by then.
#[derive(Clone, Debug)]
struct LogMark {
    at: u64,
    state: LogResume,
    out: u64,
    err: u64,
}

/// The most places in a job's log kept to read again from: past it, those
/// between the oldest and the newest are let go (the oldest is always one
/// that may be read again from, so a restart only reads more again).
const LOG_MARKS_MOST: usize = 64;

/// How far a job's output was read and shown, kept as it is read so the
/// hub can say where to read on from after a restart ([`ReadFrom`]).
struct ReadProgress {
    /// Its log, from where reading began: a mark before each look, the
    /// bytes each stream was given out since, and those still to skip
    /// (shown before a restart, read again).
    marks: std::collections::VecDeque<LogMark>,
    given_out: u64,
    given_err: u64,
    skip_out: u64,
    skip_err: u64,
    /// Whether any of its log was read: what the `Redactor`s hold is its.
    logged: bool,
}

impl ReadProgress {
    fn from(read: &ReadFrom) -> ReadProgress {
        let first = LogMark { at: read.log_at, state: read.log_state.clone(), out: 0, err: 0 };
        ReadProgress { marks: std::collections::VecDeque::from([first]), given_out: 0, given_err: 0, skip_out: read.log_skip_out, skip_err: read.log_skip_err, logged: false }
    }

    /// A look of the log is about to be read from `at`, the decoder as it
    /// stands there.
    fn mark(&mut self, at: u64, decoder: &LogDecoder) {
        self.logged = true;
        if self.marks.back().is_some_and(|m| m.at == at) {
            return;
        }
        self.marks.push_back(LogMark { at, state: decoder.resume_point(), out: self.given_out, err: self.given_err });
        if self.marks.len() > LOG_MARKS_MOST {
            self.marks.remove(1);
        }
    }

    /// What of `bytes` a stream's piece of the log is shown, past what is
    /// still to be skipped: every byte is counted as given out.
    fn take<'a>(&mut self, stream: pill_proto::wire::JobStream, bytes: &'a [u8]) -> &'a [u8] {
        let (given, skip) = match stream {
            pill_proto::wire::JobStream::Stdout => (&mut self.given_out, &mut self.skip_out),
            pill_proto::wire::JobStream::Stderr => (&mut self.given_err, &mut self.skip_err),
        };
        *given += bytes.len() as u64;
        let skipped = usize::try_from(*skip).unwrap_or(usize::MAX).min(bytes.len());
        *skip -= skipped as u64;
        &bytes[skipped..]
    }

    /// Where to read on from now, the `Redactor`s holding back `held_out`
    /// and `held_err` bytes, the log read to `log_at` and the streams to
    /// `out_at` and `err_at`: the newest mark at or before every byte not
    /// shown yet, and how much of each stream past it was shown.
    fn read_from(&mut self, held_out: usize, held_err: usize, out_at: u64, err_at: u64) -> ReadFrom {
        let (held_out, held_err) = (held_out as u64, held_err as u64);
        if !self.logged {
            let first = self.marks.front().cloned().unwrap_or(LogMark { at: 0, state: LogResume::default(), out: 0, err: 0 });
            return ReadFrom {
                log_at: first.at,
                log_state: first.state,
                log_skip_out: self.skip_out,
                log_skip_err: self.skip_err,
                out_at: out_at.saturating_sub(held_out),
                err_at: err_at.saturating_sub(held_err),
            };
        }
        // Shown: all given out but what is held back, and what is still to
        // be skipped (shown before, not read again yet).
        let shown_out = (self.given_out + self.skip_out).saturating_sub(held_out);
        let shown_err = (self.given_err + self.skip_err).saturating_sub(held_err);
        while self.marks.len() > 1 && self.marks[1].out <= shown_out && self.marks[1].err <= shown_err {
            self.marks.pop_front();
        }
        let mark = self.marks.front().cloned().unwrap_or(LogMark { at: 0, state: LogResume::default(), out: 0, err: 0 });
        ReadFrom { log_at: mark.at, log_state: mark.state, log_skip_out: shown_out - mark.out, log_skip_err: shown_err - mark.err, out_at, err_at }
    }
}

/// How far a sandbox job got, as the hub's journal of the jobs it runs
/// notes it ([`ActiveJobs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivePhase {
    /// Its command's start was asked: it may run in its sandbox.
    Running,
    /// Its command exited 0 and what it brings back is on the hub
    /// (`<job>.pull.tgz`), to be handed to its thread's machine.
    DeliveringPull,
}

/// What a job's receipt is kept under ([`crate::job_receipts::ReceiptKey`]),
/// noted so a job the hub reattached to keeps one as it would have.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActiveReceipt {
    pub scope: String,
    pub tree: String,
    pub command: String,
    pub env: String,
}

/// A sandbox job the hub runs, as its journal notes it: enough to find it
/// again in its sandbox and go on after the hub restarts, and never a
/// secret (no value a job is given, no provider's key, nothing it printed).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActiveJob {
    pub job: String,
    pub provider_id: String,
    pub sandbox_id: String,
    /// The sandbox was made for it (else it runs in one named).
    pub made: bool,
    /// It keeps the sandbox it made.
    pub keep: bool,
    /// Where its files are kept in the sandbox.
    pub state_dir: String,
    pub phase: ActivePhase,
    /// When it must have ended, in the hub's wall-clock milliseconds.
    pub deadline_epoch_ms: i64,
    /// The machine what it brings back is handed to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ActiveReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<pill_proto::sandbox_jobs::PackGit>,
    /// Where its output is read on from ([`ReadFrom`]).
    #[serde(default)]
    pub read: ReadFrom,
    /// How its command exited, noted before its files are dropped in its
    /// sandbox: a hub that restarts after ends it so, never looking again
    /// for files that are gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exited: Option<i32>,
}

/// What a file of the hub's notes at `path` holds: nothing where there is
/// none yet. Err where it could not be read, or is not one.
fn read_notes<T: serde::de::DeserializeOwned>(path: &std::path::Path) -> Result<Vec<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// The hub's journal of the sandbox jobs it runs ([`ActiveJob`]), kept on
/// its disk beside the [`Ledger`]: each noted right before its command's
/// start is asked, kept as its output is read, and let go once its end is
/// recorded. A hub that starts again reattaches to every one still noted.
/// Written whole through a file of its own renamed over the last.
pub struct ActiveJobs {
    path: PathBuf,
    lock: Mutex<()>,
}

impl ActiveJobs {
    pub fn new(path: PathBuf) -> ActiveJobs {
        ActiveJobs { path, lock: Mutex::new(()) }
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn read(&self) -> Vec<ActiveJob> {
        read_notes(&self.path).unwrap_or_default()
    }

    fn write(&self, all: &[ActiveJob]) {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let written = serde_json::to_vec(all).map_err(|e| e.to_string()).and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string()));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("pill-hub: the sandbox jobs that run could not be noted at {}: {err}", self.path.display());
        }
    }

    fn change(&self, f: impl FnOnce(&mut Vec<ActiveJob>)) {
        let _held = self.guard();
        let mut all = self.read();
        let before = all.clone();
        f(&mut all);
        if all != before {
            self.write(&all);
        }
    }

    /// Notes `active`, in place of any note of its job.
    pub fn put(&self, active: ActiveJob) {
        self.change(|all| {
            all.retain(|a| a.job != active.job);
            all.push(active);
        });
    }

    /// Changes `job`'s note, if it is noted.
    pub fn update(&self, job: &str, f: impl FnOnce(&mut ActiveJob)) {
        self.change(|all| {
            if let Some(active) = all.iter_mut().find(|a| a.job == job) {
                f(active);
            }
        });
    }

    /// `job`'s end is recorded: its note is let go.
    pub fn remove(&self, job: &str) {
        self.change(|all| all.retain(|a| a.job != job));
    }

    pub fn get(&self, job: &str) -> Option<ActiveJob> {
        let _held = self.guard();
        self.read().into_iter().find(|a| a.job == job)
    }

    pub fn all(&self) -> Vec<ActiveJob> {
        let _held = self.guard();
        self.read()
    }

    /// As [`ActiveJobs::all`]; Err where they could not be read, never
    /// taken for none.
    pub(crate) fn try_all(&self) -> Result<Vec<ActiveJob>, String> {
        let _held = self.guard();
        read_notes(&self.path)
    }
}

/// Where a job's runner is told where its output was read to as it is
/// shown ([`ReadFrom`]), to note it in the journal once what was shown up to
/// there is kept on the hub's disk: never ahead of it (output lost at a
/// restart), never behind it (output shown twice).
pub type ReadSink = Arc<dyn Fn(ReadFrom) + Send + Sync>;

/// How a job's runner has all its output shown so far written to the hub's
/// disk, waited on: done right before its exit is noted in the journal, so
/// a hub that restarts after and ends it as it exited still has the last of
/// what it printed (a write while it runs comes every few seconds alone).
pub type FlushSink = Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

/// How a job's runner is told, by its id, the sandbox made for the job that
/// it keeps, waited on ([`JobRun::on_kept`]).
pub type KeptSink = Arc<dyn Fn(String) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync>;

/// How a job notes itself in the hub's journal as it runs
/// ([`JobRun::active`]): the journal, what its note says beyond its
/// sandbox, its deadline and its output read so far (filled in as it runs),
/// and where its reads go (`read_to`; none: noted in the journal after each
/// look, as it is read), and how its output is written to disk before its
/// exit is noted (`flush`; none: nothing to write).
#[derive(Clone)]
pub struct ActiveRun {
    pub journal: Arc<ActiveJobs>,
    pub entry: ActiveJob,
    pub read_to: Option<ReadSink>,
    pub flush: Option<FlushSink>,
}

/// The hub's wall clock, in milliseconds, at `until`.
fn epoch_ms_at(until: tokio::time::Instant) -> i64 {
    let now = tokio::time::Instant::now();
    let left = i64::try_from(until.saturating_duration_since(now).as_millis()).unwrap_or(i64::MAX / 2);
    crate::job_output::now_ms().saturating_add(left)
}

/// A step's failure in words: the plugin's own error where it said one,
/// else its stderr (redacted, cut), else how much it printed, so a failure
/// is never only an exit code.
fn said(what: &str, called: &Called, hidden: &[&str]) -> String {
    let err = told(called.stderr.trim(), hidden);
    let err: String = err.chars().rev().take(SAID_MOST).collect::<Vec<_>>().into_iter().rev().collect();
    let code = called.code.map(|c| format!("exited {c}")).unwrap_or_else(|| "was stopped".into());
    let plugin = plugin_said(called).map(|m| told(&m, hidden));
    match (plugin, err.is_empty()) {
        (Some(m), _) => format!("{what} {code}: {m}"),
        (None, false) => format!("{what} {code}: {err}"),
        (None, true) if called.stdout.trim().is_empty() => format!("{what} {code} and printed nothing"),
        (None, true) => format!("{what} {code} and said no more ({} bytes of output, no error)", called.stdout.len()),
    }
}

/// The error a plugin said, its message (else its code): in its answer, or
/// printed at the end of the command's own output where `exec`'s session
/// was lost partway through it. A plugin that says its error on a line of
/// its own after output cut short (no line break) leaves the two on one
/// line, which is no JSON as a whole (`pill-sandbox-home` does, as of
/// 2026-12-10).
fn plugin_said(called: &Called) -> Option<String> {
    let error = plugin_error(called)?;
    let said = |key: &str| error[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    said("message").or_else(|| said("code"))
}

/// The error a plugin said (`{"code", "message"}`): in its answer, or at
/// the end of the command's own output where `exec`'s session was lost
/// partway through it (as [`plugin_said`] reads it). Only one that says a
/// message or a code.
fn plugin_error(called: &Called) -> Option<Value> {
    fn of(answer: &Value) -> Option<Value> {
        let error = &answer["error"];
        let says = |key: &str| error[key].as_str().is_some_and(|s| !s.trim().is_empty());
        (says("message") || says("code")).then(|| error.clone())
    }
    of(&called.out).or_else(|| {
        let last = called.stdout.lines().rev().map(str::trim).find(|l| !l.is_empty())?;
        let at = last.rfind("{\"error\"")?;
        of(&serde_json::from_str::<Value>(&last[at..]).ok()?)
    })
}

/// The error code a plugin said, where [`plugin_said`] finds its message.
fn plugin_error_code(called: &Called) -> Option<String> {
    plugin_error(called)?["code"].as_str().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned)
}

/// A plugin's refusal of a command because its sandbox is not ready to
/// run one: worth asking the sandbox's `status` about before looking again.
fn is_not_ready_code(code: &str) -> bool {
    matches!(code, "sandbox_not_ready" | "boat_starting" | "sandbox_starting" | "sandbox_restoring" | "sandbox_resuming" | "sandbox_securing" | "machine_not_running")
}

/// States a not-ready refusal may name that pass on their own.
const NOT_READY_PASSING: &[&str] = &["updating", "starting", "resuming", "provisioning", "provisioned", "cloning", "restoring", "init"];
/// States a not-ready refusal may name that no wait gets past.
const NOT_READY_FOR_GOOD: &[&str] = &["archived", "stopped", "error", "failed", "cancelled", "deleted"];

/// A not-ready refusal that passes on its own: the sandbox is being made,
/// woken, restored or updated, and runs again after. A provider's status
/// may read `running` meanwhile (its control plane ahead of its worker).
fn is_transient_not_ready(code: &str, message: &str) -> bool {
    match code {
        // boat.dev's own retryable refusal of a command while its sandbox starts.
        "boat_starting" | "sandbox_starting" | "sandbox_restoring" | "sandbox_resuming" | "sandbox_securing" => true,
        "sandbox_not_ready" => {
            let message = message.to_ascii_lowercase();
            if message.contains("is in error:") || NOT_READY_FOR_GOOD.iter().any(|state| message.contains(&format!("(state: {state})"))) {
                return false;
            }
            message.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| NOT_READY_PASSING.contains(&word))
        }
        _ => false,
    }
}

/// The exit code of a plugin's `exec` stopped for running past its time,
/// as `timeout` exits (`pill-sandbox-boat`'s `TIMED_OUT_EXIT`).
const TIMED_OUT_EXIT: i32 = 124;
/// Error codes a plugin says when its sandbox, or the way to it, did not
/// answer in time or was too busy to: worth asking again a moment later.
/// `network` is the SDK's code for no usable answer (`sandbox-sdk`'s
/// `ApiError::Network`: a connection refused or reset, a name not looked
/// up, an answer cut), unless it says the request was never sent
/// ([`NETWORK_UNSENT_SAID`]).
/// `host_failed` is boat.dev's 500 for a host of its own that failed (its
/// certificate expired, say): another host, or a fresh sandbox, may not.
const UNRESPONSIVE_CODES: &[&str] = &["sandbox_unresponsive", "command_timeout", "timeout", "unavailable", "rate_limited", "too_many_requests", "network", "host_failed"];
/// What a `network` error says, lowercase, when its plugin never sent the
/// request (an address it cannot read, a request it could not make): the
/// same for every sandbox and every try, so never asked again.
const NETWORK_UNSENT_SAID: &[&str] = &["not an address", "the request could not be made"];
/// Error codes no wait gets past: never asked again.
const PERMANENT_CODES: &[&str] = &["not_found", "invalid_input", "unauthorized", "forbidden", "quota", "bad_stdin", "bad_args", "unsupported", "unknown_command", "no_credential", "sandbox_paused"];
/// What a call's error says, lowercase, when its sandbox (or the way to
/// it) only did not answer in time: a lost socket, a gateway's 5xx.
const UNRESPONSIVE_SAID: &[&str] = &[
    "did not answer within",
    "no answer within",
    "econnreset",
    "etimedout",
    "econnrefused",
    "connection reset",
    "timed out",
    "broken pipe",
    "unexpected eof",
    "request timeout",
    "sandbox_unresponsive",
    "answered 502",
    "answered 503",
    "answered 504",
];

/// Whether `said` (an error, any case) is one of a sandbox that did not
/// answer in time ([`UNRESPONSIVE_SAID`]).
fn says_unresponsive(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    UNRESPONSIVE_SAID.iter().any(|w| said.contains(w))
}

/// Whether `said` (an error, any case) is of a sandbox its provider paused
/// while it is busy (its disk, say) and resumes by itself: waited for, as
/// its `status` may read `stopped` meanwhile. A sandbox paused until it is
/// resumed (E2B's `sandbox_paused`: "resume it first") never is.
fn says_self_resuming_pause(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    if said.contains("resume it") {
        return false;
    }
    said.contains("resumes by itself") || (said.contains("is paused") && ["disk", "504", "sandbox_unresponsive"].iter().any(|w| said.contains(w)))
}

/// How a call to a job's sandbox failed, where asking again a moment
/// later may work: it did not answer in time (or was too busy to), or it
/// is paused and resumes by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Trouble {
    unresponsive: bool,
    pausing: bool,
}

impl Trouble {
    /// A call that ended in its plugin's error: never one no wait gets
    /// past ([`PERMANENT_CODES`]), nor a command's own failure.
    fn of_called(called: &Called) -> Trouble {
        let code = plugin_error_code(called);
        if code.as_deref().is_some_and(|code| PERMANENT_CODES.contains(&code)) {
            return Trouble::default();
        }
        let message = plugin_said(called).unwrap_or_default();
        let said = format!("{message}\n{}", called.stderr);
        let unsent = code.as_deref() == Some("network") && {
            let message = message.to_ascii_lowercase();
            NETWORK_UNSENT_SAID.iter().any(|w| message.contains(w))
        };
        if unsent {
            return Trouble::default();
        }
        let coded = code.as_deref().is_some_and(|code| UNRESPONSIVE_CODES.contains(&code) || is_transient_not_ready(code, &message));
        Trouble { unresponsive: called.code == Some(TIMED_OUT_EXIT) || coded || says_unresponsive(&said), pausing: says_self_resuming_pause(&said) }
    }

    /// A call that never answered (`why`: the hub's own words of it).
    fn of_unanswered(why: &str) -> Trouble {
        Trouble { unresponsive: says_unresponsive(why), pausing: says_self_resuming_pause(why) }
    }

    fn transient(self) -> bool {
        self.unresponsive || self.pausing
    }
}

/// What one upload (the folder's pieces, then its prune script's) shares
/// across its pieces: its deadline, its transient failures sent again in
/// all, how far it got, and where it says so.
struct UploadPace<'a> {
    /// When the whole upload must have ended ([`JobRun::upload_within`]
    /// from its start, never past the job's own deadline).
    until: tokio::time::Instant,
    /// How long it was given, as said when it runs out.
    budget: Duration,
    /// Whether its sandbox was made for the job (kept after it or not):
    /// only such a one is given up for a fresh one for want of the job's
    /// time ([`JobEnd::retry_fresh`]). One the job was given (named) runs
    /// out of `until` all the same: it fails early, said so (`… did not
    /// finish within N s`), but never fails over, as no fresh sandbox may
    /// take its job.
    fails_over: bool,
    /// Transient failures sent again so far, across every piece
    /// ([`UPLOAD_TOTAL_RETRIES`]).
    retries: u32,
    /// The folder's bytes sent and its archive's size, when known: none
    /// once the folder is all sent, so a stall sending its prune script
    /// never says the folder's progress beside it.
    sent: u64,
    size: Option<u64>,
    printed: &'a (dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync),
}

impl UploadPace<'_> {
    /// Why an upload that ran out of its own time (`until`, before the
    /// job's) ended: its sandbox stalled, so a fresh one may take the job.
    fn stalled(&self, what: &str) -> Came {
        let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
        let got = match self.size {
            Some(size) => format!(" ({:.1} MiB / {:.1} MiB)", mib(self.sent), mib(size)),
            None => String::new(),
        };
        Came::transient_failed(format!("{what} did not finish within {} s{got}", self.budget.as_secs()))
    }

    /// What a send (or the pause before the next) let go by `halt` came
    /// to: out of the upload's own time while the job's (`until`) is not,
    /// a sandbox stalled; else the job's stop or end.
    fn ran_out(&self, halt: Halt, what: &str, until: tokio::time::Instant) -> Came {
        match halt {
            Halt::TimedOut if tokio::time::Instant::now() < until => self.stalled(what),
            halt => Came::Halted(halt),
        }
    }
}

/// Sends piece `n` of what a job's sandbox is sent (`text`, its base64) to
/// `part` ([`upload_line`], [`upload_part_path`]), sent again, a moment
/// later, after a failure that may pass ([`Trouble`]), at most
/// [`UPLOAD_PART_TRIES`] times in all (and [`UPLOAD_TOTAL_RETRIES`] again
/// across the upload's pieces), each try said on stderr: the piece
/// replaces itself there, so one whose answer was lost is never there
/// twice. Each send has [`UPLOAD_PART_WITHIN`], never past the upload's
/// deadline (`pace.until`); one that runs out of it before the job's
/// (`until`) is a sandbox stalled, given up for a fresh one. A failure no
/// wait gets past is said at once, as `what`.
#[allow(clippy::too_many_arguments)]
async fn upload_part(run: &JobRun, id: &str, n: usize, part: &str, text: Vec<u8>, what: &str, hidden: &[&str], stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant, pace: &mut UploadPace<'_>) -> Result<(), Came> {
    let mut tries = 1u32;
    loop {
        let left = pace.until.saturating_duration_since(tokio::time::Instant::now());
        let within = UPLOAD_PART_WITHIN.min(left.max(Duration::from_secs(1)));
        let called = match halting(job_exec(run, id, upload_line().into(), Some(text.clone()), within, vec![part.to_owned()]), stop, pace.until).await {
            Ok(called) => called,
            Err(halt) => return Err(pace.ran_out(halt, what, until)),
        };
        let (why, trouble) = match called {
            Ok(c) if c.code == Some(0) => return Ok(()),
            Ok(c) => (said(what, &c, hidden), Trouble::of_called(&c)),
            Err(why) => (format!("{what}: {why}"), Trouble::of_unanswered(&why)),
        };
        if tries >= UPLOAD_PART_TRIES || !trouble.transient() {
            let why = if tries > 1 { format!("{why} (tried {tries} times)") } else { why };
            // Unanswered every time it was sent: its sandbox, not what was
            // sent, so a fresh one may take it ([`Came::transient_failed`]).
            return Err(if trouble.transient() { Came::transient_failed(why) } else { Came::failed(why) });
        }
        // A sandbox flaky piece after piece: given up for a fresh one.
        if pace.retries >= UPLOAD_TOTAL_RETRIES {
            return Err(Came::transient_failed(format!("{why} (too many transient upload retries: {})", pace.retries)));
        }
        let pause = (run.look_every.max(Duration::from_millis(10)) * 2 * tries).min(Duration::from_secs(5));
        // A sandbox made for the job, with too little of the job's own
        // time left for the pause and another send that may take all its
        // [`UPLOAD_PART_WITHIN`]: given up now, so a fresh sandbox (with
        // its own time) may take the job rather than it timing out here,
        // as a `status` that blips is ([`drive`]).
        if pace.fails_over && until.saturating_duration_since(tokio::time::Instant::now()) < pause + UPLOAD_PART_WITHIN {
            return Err(Came::transient_failed(format!("{why} (too little time left to send it again)")));
        }
        pace.retries += 1;
        (pace.printed)(pill_proto::wire::JobStream::Stderr, retry_line(&why, n, tries + 1, hidden));
        if let Err(halt) = halting(tokio::time::sleep(pause), stop, pace.until).await {
            return Err(pace.ran_out(halt, what, until));
        }
        tries += 1;
    }
}

/// The line on stderr that says piece `n` is sent again (try `next` of
/// [`UPLOAD_PART_TRIES`]) after `why`: only its first line, so a plugin's
/// stderr of many lines never wraps the status, every secret redacted
/// (`why` may hold the hub's own unredacted words of a call) before that
/// line is taken: a secret of many lines (a PEM key) is only found whole.
fn retry_line(why: &str, n: usize, next: u32, hidden: &[&str]) -> String {
    let why = told(why, hidden);
    let why = why.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("it failed");
    format!("sandbox: {why} (piece {}); trying again ({next} of {UPLOAD_PART_TRIES})\n", n + 1)
}

/// A job's sandbox's state as its plugin says it (`status`): `starting`,
/// `running` or `stopped`, or `not_found` when it is gone.
async fn job_sandbox_state(run: &JobRun, id: &str) -> Result<String, String> {
    let called = call(&run.program, &["status", "--", id], &run.env, CALL_WITHIN).await?;
    match coded(called, "status") {
        Ok(out) => Ok(out["state"].as_str().unwrap_or("").to_owned()),
        Err((Some(code), _)) if is_not_found(&code) => Ok("not_found".into()),
        Err((_, why)) => Err(why),
    }
}

/// Sandboxes made for jobs and not destroyed, kept on the hub's disk: one
/// whose job is still running, and one whose destroy failed (`doomed`),
/// tried again until it is gone. At the hub's next start every one left is
/// destroyed but those of jobs it reattaches to, and those a job that
/// started its command keeps ([`destroy_leftovers_skipping`]). A sandbox a
/// job keeps is noted (`kept`) only until its job's end is recorded; from
/// then it is the member's.
pub struct Ledger {
    path: PathBuf,
    lock: Mutex<()>,
    /// Told of each sandbox newly noted doomed through this ledger
    /// ([`Ledger::doomed_added`]).
    doomed_added: tokio::sync::Notify,
}

/// One sandbox a job made.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Leased {
    pub provider: String,
    pub sandbox: String,
    pub job: String,
    /// Its job ended and its destroy failed: destroyed again soon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doomed: bool,
    /// Its job keeps it: noted only until the job's end is recorded
    /// ([`Ledger::forget_kept`]), so a hub that restarts before then
    /// destroys it, and says so, as it does every sandbox a job left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

impl Ledger {
    pub fn new(path: PathBuf) -> Ledger {
        Ledger { path, lock: Mutex::new(()), doomed_added: tokio::sync::Notify::new() }
    }

    /// Waits until a sandbox is newly noted doomed through this ledger, or
    /// ends at once if one was since this was last waited on. For the one
    /// task that destroys them again (`jobs::retry_doomed`).
    pub(crate) async fn doomed_added(&self) {
        self.doomed_added.notified().await;
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn read(&self) -> Vec<Leased> {
        read_notes(&self.path).unwrap_or_default()
    }

    fn write(&self, all: &[Leased]) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("tmp");
        let written = serde_json::to_vec(all).map_err(|e| e.to_string()).and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string()));
        if let Err(err) = written {
            eprintln!("pill-hub: the sandboxes jobs made could not be noted at {}: {err}", self.path.display());
        }
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Leased>)) {
        let _held = self.guard();
        let mut all = self.read();
        let before = all.clone();
        f(&mut all);
        if all != before {
            self.write(&all);
            let doomed_before = |l: &Leased| before.iter().any(|b| b.doomed && b.provider == l.provider && b.sandbox == l.sandbox);
            if all.iter().any(|l| l.doomed && !doomed_before(l)) {
                self.doomed_added.notify_one();
            }
        }
    }

    /// Notes `leased`, in place of any note of the same sandbox on the same
    /// provider: noting it again is the same note.
    pub fn add(&self, leased: Leased) {
        self.change(|all| {
            all.retain(|l| !(l.provider == leased.provider && l.sandbox == leased.sandbox));
            all.push(leased);
        });
    }

    /// The sandbox is gone (destroyed, or its provider is): its note, and
    /// what was last sent into it ([`Ledger::upload_manifest`]), let go.
    pub fn remove(&self, provider: &str, sandbox: &str) {
        self.change(|all| all.retain(|l| !(l.provider == provider && l.sandbox == sandbox)));
        self.clear_upload_manifest(provider, sandbox);
    }

    /// Its job keeps it: noted as kept until the job's end is recorded.
    pub fn keep(&self, provider: &str, sandbox: &str) {
        self.change(|all| {
            for l in all.iter_mut().filter(|l| l.provider == provider && l.sandbox == sandbox) {
                l.kept = true;
            }
        });
    }

    /// The end of `job` is recorded: the sandbox it keeps is the member's
    /// from now on, never destroyed for it.
    pub fn forget_kept(&self, job: &str) {
        self.change(|all| all.retain(|l| !(l.job == job && l.kept && !l.doomed)));
    }

    /// Its job ended and its destroy failed: destroyed again soon.
    pub fn doom(&self, provider: &str, sandbox: &str) {
        self.change(|all| {
            for l in all.iter_mut().filter(|l| l.provider == provider && l.sandbox == sandbox) {
                l.doomed = true;
            }
        });
    }

    pub fn all(&self) -> Vec<Leased> {
        let _held = self.guard();
        self.read()
    }

    /// As [`Ledger::all`]; Err where they could not be read, never taken
    /// for none.
    pub(crate) fn try_all(&self) -> Result<Vec<Leased>, String> {
        let _held = self.guard();
        read_notes(&self.path)
    }

    /// The folder the hub's upload manifests are kept in, beside the
    /// ledger: one file per sandbox a folder was sent into and that
    /// outlives its job, never in the sandbox's own work folder.
    fn manifests_dir(&self) -> PathBuf {
        self.path.parent().unwrap_or_else(|| Path::new(".")).join(UPLOAD_MANIFESTS_DIR)
    }

    /// Sandbox `sandbox` of provider `provider`'s manifest file, named by a
    /// hash of the two, so no id is ever a path.
    fn manifest_path(&self, provider: &str, sandbox: &str) -> PathBuf {
        use sha2::Digest;
        let mut digest = sha2::Sha256::new();
        digest.update(provider.as_bytes());
        digest.update([0u8]);
        digest.update(sandbox.as_bytes());
        self.manifests_dir().join(format!("{}.json", hex(&digest.finalize())))
    }

    /// What was noted sent into the sandbox, read whole; its holder holds
    /// [`Ledger::guard`].
    fn read_upload_manifest(&self, provider: &str, sandbox: &str) -> Option<UploadManifest> {
        let bytes = std::fs::read(self.manifest_path(provider, sandbox)).ok()?;
        let noted: UploadManifest = serde_json::from_slice(&bytes).ok()?;
        (noted.provider == provider && noted.sandbox == sandbox).then_some(noted)
    }

    /// Notes `files` sent into the sandbox as generation `gen`, whole,
    /// through a file of its own renamed over the last; manifests no
    /// sandbox has been sent a folder into for [`UPLOAD_MANIFEST_KEPT`] are
    /// let go on the way. Its holder holds [`Ledger::guard`].
    fn write_upload_manifest(&self, provider: &str, sandbox: &str, files: &std::collections::BTreeSet<String>, gen: u64) {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = self.manifests_dir();
        let _ = std::fs::create_dir_all(&dir);
        gc_upload_manifests(&dir, UPLOAD_MANIFEST_KEPT);
        let path = self.manifest_path(provider, sandbox);
        let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let noted = UploadManifest { provider: provider.to_owned(), sandbox: sandbox.to_owned(), files: files.iter().cloned().collect(), gen };
        let written = serde_json::to_vec(&noted).map_err(|e| e.to_string()).and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &path).map_err(|e| e.to_string()));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("pill-hub: what was sent into sandbox {sandbox} could not be noted at {}: {err}", path.display());
        }
    }

    /// The files the folder last sent into the sandbox held (or may have,
    /// where its job's end is not known), as relative paths; none when
    /// nothing was noted (a sandbox from before manifests, or one whose
    /// note was let go).
    pub fn upload_manifest(&self, provider: &str, sandbox: &str) -> Option<std::collections::BTreeSet<String>> {
        self.upload_manifest_with_gen(provider, sandbox).map(|(files, _)| files)
    }

    /// As [`Ledger::upload_manifest`], with the generation it was noted
    /// at, both read in one hold: what a folder's prune is computed from
    /// and the generation [`Ledger::note_upload_start`] is to find still
    /// noted.
    pub fn upload_manifest_with_gen(&self, provider: &str, sandbox: &str) -> Option<(std::collections::BTreeSet<String>, u64)> {
        let _held = self.guard();
        self.read_upload_manifest(provider, sandbox).map(|noted| (noted.files.into_iter().collect(), noted.gen))
    }

    /// Notes exactly `files` as what was sent into the sandbox (a sandbox
    /// made now: none), the next generation of what was ([`next_gen`]),
    /// returned.
    pub fn set_upload_manifest(&self, provider: &str, sandbox: &str, files: &std::collections::BTreeSet<String>) -> u64 {
        let _held = self.guard();
        let gen = next_gen(self.read_upload_manifest(provider, sandbox).map(|noted| noted.gen));
        self.write_upload_manifest(provider, sandbox, files, gen);
        gen
    }

    /// A folder holding `curr` is about to be unpacked in the sandbox:
    /// what was noted there and `curr` both are noted, in one hold, as a
    /// new generation, always (never fewer files, whatever came between).
    /// That generation is returned for [`Ledger::note_upload_end`] only
    /// when what was noted is still the generation `expected` its prune was
    /// computed from (none: nothing was noted): a folder sent, or a note
    /// let go, in between left files this prune never named, so its end
    /// never narrows what is noted.
    pub fn note_upload_start(&self, provider: &str, sandbox: &str, curr: &std::collections::BTreeSet<String>, expected: Option<u64>) -> Option<u64> {
        let _held = self.guard();
        let noted = self.read_upload_manifest(provider, sandbox);
        let current = noted.as_ref().map(|noted| noted.gen);
        let gen = next_gen(current);
        let mut files = curr.clone();
        files.extend(noted.into_iter().flat_map(|noted| noted.files));
        self.write_upload_manifest(provider, sandbox, &files, gen);
        (current == expected).then_some(gen)
    }

    /// The folder holding `curr` noted at generation `started` was
    /// unpacked whole: narrowed to exactly `curr` only when nothing was
    /// noted there since; else (another folder sent there meanwhile)
    /// `curr` is added to what that noted, so no file it sent is lost. A
    /// note let go meanwhile (the sandbox gone, or a folder whose files
    /// could not be read sent) stays let go.
    pub fn note_upload_end(&self, provider: &str, sandbox: &str, curr: &std::collections::BTreeSet<String>, started: u64) {
        let _held = self.guard();
        let Some(noted) = self.read_upload_manifest(provider, sandbox) else { return };
        let gen = next_gen(Some(noted.gen));
        if noted.gen == started {
            self.write_upload_manifest(provider, sandbox, curr, gen);
        } else {
            let mut files = curr.clone();
            files.extend(noted.files);
            self.write_upload_manifest(provider, sandbox, &files, gen);
        }
    }

    /// Lets go of what was noted sent into the sandbox.
    pub fn clear_upload_manifest(&self, provider: &str, sandbox: &str) {
        let _held = self.guard();
        let _ = std::fs::remove_file(self.manifest_path(provider, sandbox));
    }
}

/// The generation a manifest or a [`PendingCreate`] noted at `existing`
/// (none: nothing noted) is noted at next: above it, and above every one this hub handed out
/// before, so a note let go (the sandbox destroyed, a folder whose files
/// could not be read) and made again never comes back to a generation a
/// job still running took for its own ([`Ledger::note_upload_end`]),
/// whichever [`Ledger`] noted it. The count starts at the time the hub
/// started, in nanoseconds, so one restarted starts above what it noted
/// before too.
fn next_gen(existing: Option<u64>) -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: std::sync::OnceLock<AtomicU64> = std::sync::OnceLock::new();
    let last = LAST.get_or_init(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |since| u64::try_from(since.as_nanos()).unwrap_or(u64::MAX / 2));
        AtomicU64::new(now.max(1))
    });
    let floor = existing.unwrap_or(0).saturating_add(1);
    let mut prev = last.load(Ordering::Acquire);
    loop {
        let next = prev.saturating_add(1).max(floor);
        match last.compare_exchange_weak(prev, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return next,
            Err(seen) => prev = seen,
        }
    }
}

/// The folder beside the ledger the hub's upload manifests are kept in.
const UPLOAD_MANIFESTS_DIR: &str = "sandbox-upload-manifests";

/// How long a manifest no folder was sent with is kept: a sandbox kept
/// that long untouched was likely destroyed outside a job (or expired).
const UPLOAD_MANIFEST_KEPT: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// What the hub notes of the folder last sent into a sandbox that
/// outlives its job: every file it held, so the next folder sent there
/// removes those it no longer holds ([`prune_script`]).
#[derive(serde::Serialize, serde::Deserialize)]
struct UploadManifest {
    provider: String,
    sandbox: String,
    files: Vec<String>,
    /// Bumped on every change, so a job that ends knows whether another
    /// noted a folder sent there since its own was ([`Ledger::note_upload_end`]).
    #[serde(default)]
    gen: u64,
}

/// Removes the files in `dir` last changed longer than `kept` ago.
fn gc_upload_manifests(dir: &Path, kept: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let old = entry.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|at| now.duration_since(at).ok()).is_some_and(|age| age > kept);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// An archive's entry path as the sandbox's tar unpacks it, relative to
/// the work folder: `./`, empty and `.` parts and a trailing `/` dropped;
/// none for an absolute path, one with a `..` part or a NUL, one that is
/// not UTF-8, or one that names the work folder itself.
fn archive_path(raw: &[u8]) -> Option<String> {
    let raw = std::str::from_utf8(raw).ok()?;
    if raw.starts_with('/') || raw.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Every file (anything but a folder: a link too) a folder's archive (a
/// gzipped tar) holds, by its path relative to the work folder; none when
/// the archive cannot be read whole, so a folder that cannot be unpacked
/// changes nothing noted.
fn archive_files(archive: &Path) -> Option<std::collections::BTreeSet<String>> {
    let file = std::fs::File::open(archive).ok()?;
    let mut tar = tar::Archive::new(flate2::read::MultiGzDecoder::new(std::io::BufReader::new(file)));
    let mut files = std::collections::BTreeSet::new();
    for entry in tar.entries().ok()? {
        let entry = entry.ok()?;
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_pax_global_extensions() || kind.is_pax_local_extensions() || kind.is_gnu_longname() || kind.is_gnu_longlink() {
            continue;
        }
        if let Some(path) = archive_path(&entry.path_bytes()) {
            files.insert(path);
        }
    }
    Some(files)
}

/// How many paths one line of a [`prune_script`] removes at most.
const PRUNE_PER_LINE: usize = 64;

/// The folders `path` is in, nearest first, the work folder left out.
fn folders_of(path: &str) -> impl Iterator<Item = &str> {
    let mut at = path.len();
    std::iter::from_fn(move || {
        let cut = path[..at].rfind('/')?;
        at = cut;
        Some(&path[..cut])
    })
}

/// The script a kept sandbox runs in its work folder, before a folder sent
/// again is unpacked ([`unpack_first`]), to remove `stale`: the files the
/// folder sent before held and this one does not. Each with `rm -f`,
/// never `-r`, and never through a link out of the work folder (each
/// file's folder is checked by its real path first); then each folder
/// left empty by them (deepest first, none the new folder has files in)
/// with `rmdir`, so a folder still holding what a build made there
/// (`node_modules`, `target`) stays. Every path is quoted and starts with
/// `./`, so none is read as an option; nothing it fails to remove fails
/// the job. Paths go in lines of at most [`PRUNE_PER_LINE`].
fn prune_script(stale: &std::collections::BTreeSet<String>, curr: &std::collections::BTreeSet<String>) -> String {
    use std::collections::BTreeSet;
    let q = |path: &str| sh_quote(&format!("./{path}"));
    let mut script = String::from(
        "_pill_w=$(pwd -P) || exit 1\n\
_pill_in() { case \"$_pill_w\" in /) return 0;; esac; _pill_r=$(cd \"$1\" 2>/dev/null && pwd -P) || return 1; case \"$_pill_r/\" in \"$_pill_w\"/*) return 0;; esac; return 1; }\n\
_pill_f() { _pill_in \"$1\" || return 0; shift; rm -f -- \"$@\" 2>/dev/null; return 0; }\n\
_pill_d() { for _pill_p in \"$@\"; do _pill_in \"$_pill_p\" && rmdir -- \"$_pill_p\" 2>/dev/null; done; return 0; }\n",
    );
    let mut by_folder: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in stale {
        by_folder.entry(folders_of(path).next().unwrap_or("")).or_default().push(path);
    }
    for (folder, paths) in &by_folder {
        let folder = if folder.is_empty() { sh_quote(".") } else { q(folder) };
        for chunk in paths.chunks(PRUNE_PER_LINE) {
            script.push_str(&format!("_pill_f {folder} {}\n", chunk.iter().map(|p| q(p)).collect::<Vec<_>>().join(" ")));
        }
    }
    let kept: BTreeSet<&str> = curr.iter().flat_map(|p| folders_of(p)).collect();
    let mut folders: Vec<&str> = stale.iter().flat_map(|p| folders_of(p)).filter(|f| !kept.contains(f)).collect::<BTreeSet<_>>().into_iter().collect();
    folders.sort_by(|a, b| b.matches('/').count().cmp(&a.matches('/').count()).then_with(|| a.cmp(b)));
    for chunk in folders.chunks(PRUNE_PER_LINE) {
        script.push_str(&format!("_pill_d {}\n", chunk.iter().map(|f| q(f)).collect::<Vec<_>>().join(" ")));
    }
    script
}

/// A folder sent into a sandbox that outlives its job (kept, or named):
/// what it holds (`curr`), what the folder sent there before held as noted
/// (`prev`; none when nothing was), the script that removes what it no
/// longer holds ([`prune_script`]; none when nothing is to go), the
/// generation `prev` was read at (`seen_gen`; a sandbox made now: the one
/// it was noted empty at; none when nothing was noted), and the generation
/// noted right before its start was asked ([`Ledger::note_upload_start`]),
/// set only when what was noted was still `seen_gen` then.
struct Upload<'a> {
    ledger: &'a Ledger,
    curr: std::collections::BTreeSet<String>,
    prev: Option<std::collections::BTreeSet<String>>,
    seen_gen: Option<u64>,
    stale: usize,
    prune: Option<String>,
    started: std::sync::OnceLock<u64>,
}

/// A sandbox asked of a provider for a job, or for a thread to run in
/// (`create`), its answer not known to have come: a sandbox may have been
/// made that nothing else notes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingCreate {
    pub provider: String,
    /// The job it is for; its thread again, for one a thread runs in
    /// ([`PendingCreate::of_thread`]).
    pub job: String,
    pub thread: String,
    /// When it was last asked, or its answer was lost.
    pub at_ms: i64,
    /// Another at every ask and every lost answer ([`next_gen`]), so one
    /// noted again is never taken for what was read of it before, however
    /// soon after.
    #[serde(default)]
    pub gen: u64,
}

impl PendingCreate {
    /// `thread`'s own sandbox, asked of `provider` at `at_ms`.
    pub fn of_thread(provider: &str, thread: &str, at_ms: i64) -> PendingCreate {
        PendingCreate { provider: provider.to_owned(), job: thread.to_owned(), thread: thread.to_owned(), at_ms, gen: 0 }
    }
}

/// The `create`s a hub is asking now: each one's thread, by its provider
/// and job ([`PendingCreates::asking`]).
type Asking = std::collections::HashMap<(String, String), String>;

/// The sandboxes asked of providers and not known to be made or refused
/// ([`PendingCreate`]), kept on the hub's disk beside the [`Ledger`] (a file
/// of its own, so the ledger reads as it always did): each noted before its
/// `create` is asked, and let go only once the sandbox it made is noted (in
/// the ledger, or as its thread's), or the provider refused to make one. One
/// left is looked for at its provider by its job or its thread and destroyed
/// (`Jobs::reconcile_creates`, `SandboxLinks::reconcile_creates`). Jobs' and
/// threads' are kept apart, each in a file of its own. At most one a job (or
/// a thread) and provider. Written whole through a file of its own renamed
/// over the last.
pub struct PendingCreates {
    path: PathBuf,
    /// Those whose `create` this hub is asking now: never looked for
    /// meanwhile. Its lock is the file's too.
    asking: Mutex<Asking>,
    /// What each is noted by the time of.
    clock: Arc<dyn crate::clock::Clock>,
}

impl PendingCreates {
    pub fn new(path: PathBuf) -> PendingCreates {
        PendingCreates::with_clock(path, Arc::new(crate::clock::SystemClock))
    }

    /// As [`PendingCreates::new`], by `clock`.
    pub fn with_clock(path: PathBuf, clock: Arc<dyn crate::clock::Clock>) -> PendingCreates {
        PendingCreates { path, asking: Mutex::default(), clock }
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, Asking> {
        self.asking.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn read(&self) -> Vec<PendingCreate> {
        read_notes(&self.path).unwrap_or_default()
    }

    /// Whether any noted was asked of `provider`, its `create` running
    /// still or not. Err where they could not be read, never taken for none.
    pub(crate) fn any_at(&self, provider: &str) -> Result<bool, String> {
        let _held = self.guard();
        Ok(read_notes::<PendingCreate>(&self.path)?.iter().any(|p| p.provider == provider))
    }

    /// Changes what is noted; its caller holds [`PendingCreates::guard`].
    fn change(&self, f: impl FnOnce(&mut Vec<PendingCreate>)) {
        let mut all = self.read();
        let before = all.clone();
        f(&mut all);
        if all == before {
            return;
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("tmp");
        let written = serde_json::to_vec(&all).map_err(|e| e.to_string()).and_then(|bytes| std::fs::write(&tmp, bytes).map_err(|e| e.to_string())).and_then(|_| std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string()));
        if let Err(err) = written {
            eprintln!("pill-hub: the sandboxes being made could not be noted at {}: {err}", self.path.display());
        }
    }

    /// Notes that `run`'s sandbox is about to be asked, before it is.
    pub fn note_creating(&self, run: &JobRun) -> Creating<'_> {
        self.note(PendingCreate { provider: run.provider_id.clone(), job: run.job.clone(), thread: run.thread.clone(), at_ms: self.clock.now(), gen: 0 })
    }

    /// Notes that `provider` is about to be asked for `thread`'s own
    /// sandbox, before it is.
    pub fn note_creating_thread(&self, provider: &str, thread: &str) -> Creating<'_> {
        self.note(PendingCreate::of_thread(provider, thread, self.clock.now()))
    }

    /// Notes `asked` as about to be asked now, as of its `at_ms`.
    pub(crate) fn note(&self, asked: PendingCreate) -> Creating<'_> {
        let (provider, job) = (asked.provider.clone(), asked.job.clone());
        let mut asking = self.guard();
        asking.insert((provider.clone(), job.clone()), asked.thread.clone());
        let mut earlier = false;
        self.change(|all| {
            if let Some(p) = all.iter_mut().find(|p| p.provider == asked.provider && p.job == asked.job) {
                earlier = true;
                (p.at_ms, p.gen) = (asked.at_ms, next_gen(Some(p.gen)));
            } else {
                all.push(PendingCreate { gen: next_gen(None), ..asked });
            }
        });
        Creating { all: self, provider, job, earlier }
    }

    /// Notes one that was being made as an earlier hub stopped, unless it is
    /// noted already.
    pub fn add(&self, pending: PendingCreate) {
        let _held = self.guard();
        self.change(|all| {
            if !all.iter().any(|p| p.provider == pending.provider && p.job == pending.job) {
                all.push(pending);
            }
        });
    }

    /// Whether this hub is asking `provider` for `job`'s sandbox now.
    pub fn asking(&self, provider: &str, job: &str) -> bool {
        self.guard().contains_key(&(provider.to_owned(), job.to_owned()))
    }

    /// Whether this hub is asking any provider for a sandbox for `thread`
    /// now, its own or a job's of its. Any: two providers may be one
    /// account, each listing what the other made.
    pub(crate) fn asking_thread(&self, thread: &str) -> bool {
        self.guard().values().any(|t| t == thread)
    }

    /// Those whose answer is not coming to this hub any more: to be looked
    /// for at their providers.
    pub fn unanswered(&self) -> Vec<PendingCreate> {
        let asking = self.guard();
        self.read().into_iter().filter(|p| !asking.contains_key(&(p.provider.clone(), p.job.clone()))).collect()
    }

    /// `pending` was looked for, and needs no more looking: let go, unless
    /// it was asked again, or its answer lost again, since it was read.
    pub fn settle(&self, pending: &PendingCreate) {
        let asking = self.guard();
        if !asking.contains_key(&(pending.provider.clone(), pending.job.clone())) {
            self.change(|all| all.retain(|p| p != pending));
        }
    }
}

/// A `create` this hub is asking now ([`PendingCreates::note_creating`]).
/// Dropped with no answer said (its job's runner let go), it stays noted.
pub struct Creating<'a> {
    all: &'a PendingCreates,
    provider: String,
    job: String,
    /// An earlier `create` for the same there was never answered: noted
    /// still, whatever this one's answer is.
    earlier: bool,
}

impl Creating<'_> {
    /// Its sandbox is noted elsewhere (in the [`Ledger`], or as its
    /// thread's), or none was made.
    pub fn answered(self) {
        if !self.earlier {
            let _held = self.all.guard();
            self.all.change(|all| all.retain(|p| !(p.provider == self.provider && p.job == self.job)));
        }
    }

    /// It failed, and may have made one all the same: looked for from now.
    pub fn unanswered(self) {
        let _held = self.all.guard();
        let now = self.all.clock.now();
        self.all.change(|all| {
            for p in all.iter_mut().filter(|p| p.provider == self.provider && p.job == self.job) {
                (p.at_ms, p.gen) = (now, next_gen(Some(p.gen)));
            }
        });
    }
}

impl Drop for Creating<'_> {
    fn drop(&mut self) {
        self.all.guard().remove(&(std::mem::take(&mut self.provider), std::mem::take(&mut self.job)));
    }
}

/// Error codes a `create` gives only before it makes anything.
const NOTHING_MADE_CODES: [&str; 8] = ["invalid_input", "unsupported", SIZE_REFUSED, "unauthorized", "forbidden", "api_key_action_forbidden", "quota_exceeded", "rate_limited"];

/// Whether a failed `create` surely made no sandbox: the provider refused
/// it, in a code of its own ([`NOTHING_MADE_CODES`]). Any other failure (no
/// answer, one dropped for a leaked secret, a sandbox that never started)
/// may have left one.
pub fn nothing_made(err: &PluginError) -> bool {
    !err.transport && !err.leaked && err.code.as_deref().map(str::trim).is_some_and(|code| NOTHING_MADE_CODES.iter().any(|c| c.eq_ignore_ascii_case(code)))
}

/// Runs a job's command in a sandbox, from making it to destroying it,
/// telling `printed` what it prints (and what becomes of the sandbox) as
/// it goes. The sandbox it made is destroyed however the job ends (it
/// exited, failed, ran out of time or was stopped) unless it is kept; a
/// command that may still run when the job is let go is ended first.
pub async fn run_job(run: &JobRun, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), stop: tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>) -> JobEnd {
    if *stop.borrow() {
        return JobEnd::stopped();
    }
    // Its time runs from before its sandbox is made.
    let until = job_deadline(&run.asked);
    // The sandbox: the one named, or one made now. Making it is never cut
    // short, so a sandbox made is always known, and destroyed.
    match &run.asked.sandbox {
        Some(id) => run_in(run, id.clone(), false, until, printed, stop, ledger).await,
        None => match create_sandbox(run).await {
            Ok(id) => run_in(run, id, true, until, printed, stop, ledger).await,
            Err(err) => JobEnd::failed(could_not_make(run, &err)),
        },
    }
}

/// When a job asked now must have ended: its time (`timeout_s`) from now.
/// A placed job takes it once its sandbox is made, right before each
/// [`run_in`], so its waits for a provider and the making never count;
/// [`run_job`] takes it before it makes one.
pub fn job_deadline(asked: &pill_proto::JobSandbox) -> tokio::time::Instant {
    tokio::time::Instant::now() + Duration::from_secs(u64::from(asked.timeout()))
}

/// Why a provider made no sandbox for a job, in words, every secret the
/// job hides redacted.
pub fn could_not_make(run: &JobRun, err: &PluginError) -> String {
    let hidden: Vec<&str> = run.hidden.iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
    format!("{} could not make a sandbox: {}", run.provider, told(&err.said(), &hidden))
}

/// Makes a new sandbox for a job on its provider: its id, or why none was
/// made (the plugin's own error code kept, to tell whether another
/// provider may be tried). Never cut short, so a sandbox made is known.
pub async fn create_sandbox(run: &JobRun) -> Result<String, PluginError> {
    create_sandbox_said(run).await.map(|(id, _)| id)
}

/// As [`create_sandbox`], with the base the plugin says it started the
/// sandbox from (`image` in its answer, optional), so a job can say when a
/// provider fell back from the base it asked for.
pub async fn create_sandbox_said(run: &JobRun) -> Result<(String, Option<String>), PluginError> {
    // A sandbox it cannot make as asked is refused before `create`: what
    // was asked is wrong for it, so it neither fails over nor counts
    // against the provider ([`NO_FAILOVER_CODES`]). A size or GPU one
    // provider cannot give is another's to try ([`SIZE_REFUSED`]), and so
    // is a base, where that is what it refused ([`base_refused`]).
    let sized = run.shape != pill_proto::JobShape::default();
    let refused = |e: PluginError| if sized && matches!(e.code.as_deref(), Some("invalid_input" | "unsupported")) { PluginError { code: Some(SIZE_REFUSED.into()), ..e } } else { e };
    let args = run.create_args().map_err(|why| refused(PluginError { code: Some("unsupported".into()), message: why, transport: false, leaked: false }))?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let called = call(&run.program, &args, &run.env, CREATE_WITHIN).await.map_err(PluginError::transport)?;
    let out = answer_err(called, "create").map_err(refused).map_err(|e| base_refused(e, Some(run.effective_image())))?;
    let id = out["id"].as_str().ok_or_else(|| PluginError::transport("create: the plugin gave no sandbox `id`".into()))?;
    let image = image_said(&out);
    sandbox_id(id).map(|id| (id.to_owned(), image)).map_err(PluginError::transport)
}

/// Notes the sandbox `id` a job's runner just made in the hub's ledger, at
/// once, before anything else is said of it (the record's word that the job
/// keeps it included): a hub that stops at any point after the provider
/// made it destroys it when it starts again, and says so of a job that
/// keeps it, so no sandbox is ever left running that nothing knows of. A
/// sandbox the job keeps is noted so from the start. Noting it again is
/// the same note ([`Ledger::add`] keeps one per provider and sandbox).
pub fn note_made(ledger: &Ledger, run: &JobRun, id: &str) {
    ledger.add(Leased { provider: run.provider_id.clone(), sandbox: id.to_owned(), job: run.job.clone(), doomed: false, kept: run.asked.keep });
}

/// A job's command run in sandbox `id` (`made` for it, or one named),
/// from there to its end by `until` ([`job_deadline`], taken by a placed
/// job right before this, once its sandbox is made): as [`run_job`] does
/// once it has its sandbox.
pub async fn run_in(run: &JobRun, id: String, made: bool, until: tokio::time::Instant, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), stop: tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>) -> JobEnd {
    run_in_reached(run, id, made, until, printed, stop, ledger).await.1
}

/// How far a job got in its sandbox, as its provider's breaker counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached {
    /// Its command ran: it exited (whatever its code), or was stopped or
    /// out of time after it started while its looks answered. The provider
    /// did its part, whatever the command did after.
    Started,
    /// A sandbox made for it failed before its command's start was asked:
    /// the provider's fault, kept or not.
    SandboxFailed,
    /// Neither: stopped or out of time before it started or while its looks
    /// were failing (or before any answered), its folder not read here or
    /// not unpacked there, a start asked but never confirmed, a command lost
    /// or gone once it ran, or a sandbox it was given (not made for it)
    /// failing.
    Neither,
}

/// How far [`drive`] got with a job's command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartPhase {
    /// Its start was not asked yet: nothing of it ran.
    BeforeStart,
    /// Its start was asked and never confirmed: it may run, so it is ended
    /// when the job is let go, though it may never have run.
    StartAsked,
    /// Its start was confirmed: it ran.
    Running,
    /// Its start was confirmed, but its last looks failed (or none has
    /// answered yet): it may still run, though whether the provider still
    /// holds it is not known, so a halt here is not counted as its command
    /// having run.
    LooksFailing,
}

/// How far a job got, as its provider's breaker counts it ([`Reached`]):
/// only a command that ran (and was last seen answering) clears the
/// breaker, and only a sandbox made for it failing before its start was
/// asked counts against the provider.
fn classify_reached(phase: StartPhase, made: bool, came: &Came) -> Reached {
    match came {
        Came::Failed { .. } if made && phase == StartPhase::BeforeStart => Reached::SandboxFailed,
        Came::Failed { .. } | Came::NotUnpacked | Came::Unsent(_) => Reached::Neither,
        Came::Exited(..) | Came::Halted(_) | Came::PullFailed(_) if phase == StartPhase::Running => Reached::Started,
        Came::PullFailed(_) => Reached::Neither,
        Came::Exited(..) | Came::Halted(_) => Reached::Neither,
    }
}

/// As [`run_in`], with how far the job got ([`Reached`]).
pub async fn run_in_reached(run: &JobRun, id: String, made: bool, until: tokio::time::Instant, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), mut stop: tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>) -> (Reached, JobEnd) {
    use pill_proto::wire::JobStream;
    let hidden: Vec<&str> = run.hidden.iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
    let say = |text: String| printed(JobStream::Stderr, format!("sandbox: {}\n", told(&text, &hidden)));
    if made {
        if let Some(ledger) = ledger {
            // Noted already by a runner that made it (`note_made`, at once):
            // noted again, the same note.
            note_made(ledger, run, &id);
        }
        say(format!("made {id} on {}", run.provider));
    } else {
        say(format!("running in {id} on {}", run.provider));
    }
    // A folder sent into a sandbox that outlives the job is noted on the
    // hub, so the next one sent there removes the files it no longer holds
    // ([`Upload`]). A sandbox made now starts from nothing: one it keeps is
    // noted empty from the start (sent no folder now, or one never
    // unpacked, the next one sent there is never taken for one from before
    // manifests), one destroyed after it is never noted.
    let mut made_gen = None;
    if made {
        if let Some(ledger) = ledger {
            if run.asked.destroys() {
                ledger.clear_upload_manifest(&run.provider_id, &id);
            } else {
                made_gen = Some(ledger.set_upload_manifest(&run.provider_id, &id, &std::collections::BTreeSet::new()));
            }
        }
    }
    let notes = ledger.filter(|_| run.folder.is_some() && !run.asked.destroys());
    let upload = match (notes, &run.folder) {
        (Some(ledger), Some(folder)) => {
            let folder = folder.clone();
            tokio::task::spawn_blocking(move || archive_files(&folder)).await.ok().flatten().map(|curr| {
                // What was noted and its generation, read in one hold: the
                // prune is computed from exactly that generation.
                let (prev, seen_gen) = if made {
                    (None, made_gen)
                } else {
                    ledger.upload_manifest_with_gen(&run.provider_id, &id).map_or((None, None), |(files, gen)| (Some(files), Some(gen)))
                };
                let stale: std::collections::BTreeSet<String> = prev.as_ref().map(|prev| prev.difference(&curr).cloned().collect()).unwrap_or_default();
                let prune = (!stale.is_empty()).then(|| prune_script(&stale, &curr));
                Upload { ledger, stale: stale.len(), curr, prev, seen_gen, prune, started: std::sync::OnceLock::new() }
            })
        }
        _ => None,
    };
    let (phase, came) = drive(run, &id, made, printed, &mut stop, until, &hidden, upload.as_ref()).await;
    // Unpacked whole (its command ran): exactly what it held is noted,
    // unless another folder was sent there meanwhile ([`Ledger::note_upload_end`]).
    // Anything else, once its start was asked, leaves what it may have
    // added noted too ([`drive`] noted it before), never fewer; a folder
    // whose files the hub could not read, unpacked there or maybe, leaves
    // nothing noted, so the next one sent says so rather than miss them.
    if phase != StartPhase::BeforeStart {
        match (&upload, notes) {
            (Some(upload), _) if matches!(came, Came::Exited(..)) => {
                if let Some(&started) = upload.started.get() {
                    upload.ledger.note_upload_end(&run.provider_id, &id, &upload.curr, started);
                }
            }
            (None, Some(ledger)) if !matches!(came, Came::NotUnpacked) => {
                ledger.clear_upload_manifest(&run.provider_id, &id);
                say(format!("warning: the folder's file list could not be read; the next folder sent into {id} cannot prune what this one held"));
            }
            _ => {}
        }
    }
    finish_in(run, &id, made, phase, came, &mut stop, ledger, &hidden, &say).await
}

/// A job the hub was running when it stopped, found again in its sandbox
/// as its journal noted it (`active`, [`ActiveJobs`]) once it started
/// again: looked at from where its output was read to
/// ([`ReadFrom`]: nothing shown twice, nothing held back lost), and from
/// there as [`run_in_reached`] goes on: what it brings back, its command
/// ended (and its files dropped) where it may still run or its sandbox is
/// kept, and the sandbox made for it destroyed unless it keeps it. Nothing
/// is made, sent, pruned or started again; what was noted of the folder
/// sent stays as noted (never fewer files). Past its deadline (`until` is
/// now or before) it is looked at once and, unless it exited meanwhile,
/// stopped as out of time. `printed` says nothing of a job the hub cannot
/// hide its secrets from any more: its caller gives none then.
#[allow(clippy::too_many_arguments)]
pub async fn reattach_in_reached(run: &JobRun, active: &ActiveJob, until: tokio::time::Instant, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), mut stop: tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>) -> (Reached, JobEnd) {
    use pill_proto::wire::JobStream;
    let hidden: Vec<&str> = run.hidden.iter().map(String::as_str).filter(|s| !s.is_empty()).collect();
    let say = |text: String| printed(JobStream::Stderr, format!("sandbox: {}\n", told(&text, &hidden)));
    let id = active.sandbox_id.clone();
    let past_deadline = until <= tokio::time::Instant::now();
    let (phase, came) = drive_looks(run, &id, active.made, None, printed, &mut stop, until, &hidden, &active.read, past_deadline).await;
    // Said once it is no longer looked at, past all it printed: its output
    // read again from where the hub's disk had it keeps the offsets it had
    // before the restart, so a reader part way through it (past what was
    // on disk) reads on with nothing shown twice.
    say(format!("hub restarted; reattached to {id} on {}", run.provider));
    finish_in(run, &id, active.made, phase, came, &mut stop, ledger, &hidden, &say).await
}

/// What becomes of a job's command once it is no longer looked at (it
/// exited, failed, ran out of time or was stopped), from wherever it got
/// (`phase`): what it brings back, read from a command that exited 0 before
/// its sandbox is let go; a command that may still run ended (and, in a
/// sandbox that outlives it, its files dropped); the sandbox made for it
/// destroyed unless it keeps it; and how the job ended.
#[allow(clippy::too_many_arguments)]
async fn finish_in(run: &JobRun, id: &str, made: bool, phase: StartPhase, mut came: Came, stop: &mut tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>, hidden: &[&str], say: &(dyn Fn(String) + Send + Sync)) -> (Reached, JobEnd) {
    use pill_proto::JobState;
    // What it brings back is read before its sandbox is let go, and only
    // from a command that exited 0. Once it is on the hub, a hub that
    // restarts hands it on from there ([`ActivePhase::DeliveringPull`]).
    let mut delivering = false;
    if matches!(came, Came::Exited(0, _)) && run.asked.pull.is_some() {
        match pull_back(run, id, stop, hidden).await {
            Ok(said) => {
                say(said);
                delivering = true;
            }
            Err(failed) => came = failed,
        }
    }
    // How it exited (0, one whose files could not be brought back), noted
    // before its files are dropped there or its sandbox destroyed: a hub
    // that restarts from here ends it so. All it printed is on the hub's
    // disk first, so that hub still shows the last of it.
    let exited = match &came {
        Came::Exited(code, _) => Some(*code),
        Came::PullFailed(_) => Some(0),
        _ => None,
    };
    if let (Some(code), Some(active)) = (exited, &run.active) {
        if let Some(flush) = &active.flush {
            flush().await;
        }
        let (journal, job) = (active.journal.clone(), run.job.clone());
        let _ = tokio::task::spawn_blocking(move || {
            journal.update(&job, |noted| {
                if delivering {
                    noted.phase = ActivePhase::DeliveringPull;
                }
                noted.exited = Some(code);
            })
        })
        .await;
    }
    // From the moment its start was asked it may run.
    let may_run = phase != StartPhase::BeforeStart;
    // A command that may still run is ended, in a sandbox kept or not: one
    // destroyed lazily stops billing no later. One whose files could not
    // be brought back had exited already.
    if may_run && !matches!(came, Came::Exited(..) | Came::PullFailed(_)) {
        let _ = call_env(&run.program, &["exec", "--", id, "sh", "-c", end_line(&run.dir()).as_str()], &run.env, &timed(EXEC_WITHIN), EXEC_WITHIN, None).await;
    }
    // A sandbox made for it that failed before its start was asked is
    // destroyed, even one the job was to keep: nothing of it ran, and a
    // sandbox that broke on its way up is not worth keeping (it would bill
    // until its time to live, or for good). Its runner was never told the
    // job keeps it ([`JobRun::on_kept`]), so another may be made in its
    // place. What was noted of it is let go with it.
    let broken_before_start = made && !may_run;
    if broken_before_start && !run.asked.destroys() {
        if let Some(ledger) = ledger {
            ledger.clear_upload_manifest(&run.provider_id, id);
        }
    }
    // One it was to keep, destroyed here. One whose destroy failed is doomed
    // instead, and destroyed by a later try (`destroy_leftovers`).
    let mut destroyed_kept = false;
    if run.asked.destroys() || broken_before_start {
        let mut gone = Err(String::new());
        for _ in 0..2 {
            gone = call(&run.program, &["destroy", "--", id], &run.env, CALL_WITHIN).await.and_then(|c| answer(c, "destroy")).map(|_| ());
            if gone.is_ok() {
                break;
            }
        }
        match (gone, ledger) {
            (Ok(()), ledger) => {
                if let Some(ledger) = ledger {
                    ledger.remove(&run.provider_id, id);
                }
                destroyed_kept = broken_before_start && !run.asked.destroys();
                say(format!("destroyed {id}"));
            }
            (Err(why), Some(ledger)) => {
                ledger.doom(&run.provider_id, id);
                say(format!("{id} could not be destroyed yet, and is tried again soon: {why}"));
            }
            (Err(why), None) => say(format!("{id} could not be destroyed: {why}")),
        }
    } else {
        // Kept: the member's once its end is recorded (its runner lets go
        // of the note then, `Ledger::forget_kept`); noted as kept until then.
        // Never destroyed for it once its command's start was asked: a hub
        // that restarts meanwhile reattaches to it ([`ActiveJobs`]) or ends
        // the job leaving it the member's.
        if made {
            if let Some(ledger) = ledger {
                ledger.keep(&run.provider_id, id);
            }
        }
        if may_run && matches!(came, Came::Exited(..) | Came::PullFailed(_)) {
            let _ = call_env(&run.program, &["exec", "--", id, "sh", "-c", end_line(&run.dir()).as_str()], &run.env, &timed(EXEC_WITHIN), EXEC_WITHIN, None).await;
        }
        say(kept_line(run, id, made));
    }
    let reached = classify_reached(phase, made, &came);
    let mut end = match came {
        Came::Exited(0, _) => JobEnd { state: JobState::Done, exit_code: Some(0), reason: None, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false },
        Came::NotUnpacked => JobEnd { state: JobState::Failed, exit_code: Some(UNPACK_FAILED), reason: Some("The folder could not be unpacked in the sandbox".into()), fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false },
        Came::Exited(code, reason) => JobEnd { state: JobState::Failed, exit_code: Some(code), reason, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false },
        // Never started, in a sandbox made for it (one it was to keep too,
        // destroyed above all the same and never told as the one it keeps):
        // the provider's fault, and nothing of it ran, so another may run
        // it. Never one in a sandbox it was given (named), nor one whose
        // start was asked. Failed so only because its sandbox did not
        // answer: a fresh one may run it, on the same provider too
        // ([`JobEnd::retry_fresh`]).
        Came::Failed { why, transient } => {
            let fail_over = broken_before_start;
            JobEnd { fail_over, retry_fresh: fail_over && transient, ..JobEnd::failed(told(&why, hidden)) }
        }
        Came::Unsent(why) => JobEnd::failed(told(&why, hidden)),
        Came::Halted(Halt::Stopped) => JobEnd::stopped(),
        Came::Halted(Halt::TimedOut) => JobEnd { timed_out: true, ..JobEnd::failed(format!("It ran past its {} s and was stopped", run.asked.timeout())) },
        // Its command did exit 0: said so, though the job fails.
        Came::PullFailed(why) => JobEnd { exit_code: Some(0), ..JobEnd::failed(format!("It exited 0, and its files could not be brought back: {}", told(&why, hidden))) },
    };
    end.sandbox_destroyed = destroyed_kept;
    (reached, end)
}

/// How long bringing a job's files back from its sandbox may take, from
/// its pack there to its last piece read: as long as a folder's pack on a
/// thread's machine and its read may.
const PULL_WITHIN: Duration = Duration::from_secs(pill_proto::sandbox_jobs::SANDBOX_PULL_MOST_S as u64);
/// How many reads of one piece of a pulled archive may fail in a row,
/// each asking for less, before the pull fails.
const PULL_READ_TRIES: u32 = 6;
/// How many reads in a row its sandbox may not answer in time (or be too
/// busy to), each after a longer pause, before the pull fails: well
/// within [`PULL_WITHIN`] at the hub's look.
const PULL_UNANSWERED_MOST: u32 = 24;
/// How a sandbox's pack of what a job brings back exits when a path is not
/// there.
const PULL_NOT_THERE: i32 = 3;

/// The line a sandbox runs, in the job's work folder, to pack what the job
/// brings back: the paths it is given as its arguments (`"$@"`, never put
/// in the line itself), each refused unless it is inside the work folder
/// by its real path and not a link; then every regular file under them,
/// never following a link (`find`'s own way) and none whose name breaks a
/// line, packed into `archive` (a gzipped tar), capped at `most` bytes as
/// it is written (on a Mac, with no `._` file of any file's attributes). Ends by printing `pill-pull <size> <sha256>`. Exits
/// [`PULL_NOT_THERE`] for a path that is not there, 4 for one refused.
pub fn pull_pack_line(archive: &str, most: u64) -> String {
    format!(
        "w=$(pwd -P) || exit 1; a={a}; l=\"$a.list\"; rm -f \"$a\" \"$l\" \"$l.bad\"; trap 'rm -f \"$l\" \"$l.bad\"' EXIT; \
nl=$(printf '\\nx'); nl=${{nl%x}}; : > \"$l\" || exit 1; \
for g in \"$@\"; do \
case \"$g\" in ''|/*|'~'*|-*|..|../*|*/..|*/../*) echo \"pull: $g is not inside the work folder\" >&2; exit 4;; esac; \
case \"$g\" in *\"$nl\"*) echo 'pull: a path breaks a line' >&2; exit 4;; esac; \
if [ -L \"$g\" ]; then echo \"pull: $g is a link, and only files come back\" >&2; exit 4; fi; \
if [ ! -e \"$g\" ]; then echo \"pull: $g is not there\" >&2; exit {gone}; fi; \
r=$(cd \"$(dirname -- \"$g\")\" && pwd -P) || exit {gone}; \
case \"$r/\" in \"$w\"/*) ;; *) echo \"pull: $g is outside the work folder\" >&2; exit 4;; esac; \
find \"./$g\" -type f ! -path \"*$nl*\" -print >> \"$l\" || exit 1; done; \
if tar --verbatim-files-from --version > /dev/null 2>&1; then u='--verbatim-files-from --no-unquote'; elif tar --version 2>/dev/null | grep -q 'GNU tar'; then u=--no-unquote; else u=; fi; \
{{ COPYFILE_DISABLE=1 tar $u -czf - -T \"$l\" || : > \"$l.bad\"; }} | head -c {past} > \"$a\" || {{ rm -f \"$a\"; exit 1; }}; \
s=$(wc -c < \"$a\" | tr -d ' '); if [ \"$s\" -gt {most} ]; then rm -f \"$a\"; echo 'pull: its files pack past {mib} MiB, the most brought back' >&2; exit 4; fi; \
if [ -e \"$l.bad\" ]; then rm -f \"$a\"; echo 'pull: its files could not be packed' >&2; exit 1; fi; \
d=$( (sha256sum \"$a\" 2>/dev/null || shasum -a 256 \"$a\") | cut -d' ' -f1); \
printf '{said} %s %s\\n' \"$s\" \"$d\"",
        a = sh_quote(archive),
        gone = PULL_NOT_THERE,
        past = most + 1,
        mib = most / (1024 * 1024),
        said = pill_proto::sandbox_jobs::PULL_SAID,
    )
}

/// What a sandbox's pack of what a job brings back said: its size and
/// SHA-256 (in hex).
pub fn pull_pack_said(stdout: &str) -> Option<(u64, String)> {
    let said = pill_proto::sandbox_jobs::PULL_SAID;
    let line = stdout.lines().rev().find(|l| l.starts_with(said))?;
    let mut parts = line[said.len()..].split_whitespace();
    let size = parts.next()?.parse().ok()?;
    let sha = parts.next()?.to_ascii_lowercase();
    (sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit())).then_some((size, sha))
}

/// The line that reads at most `most` bytes of a pulled archive in its
/// sandbox, from byte `at`, in base64: `{"piece": ...}`, or `{"gone":
/// true}` once the archive is not there.
pub fn pull_read_line(archive: &str, at: u64, most: usize) -> String {
    format!(
        "a={a}; [ -f \"$a\" ] || {{ echo '{{\"gone\":true}}'; exit 0; }}; b=$(tail -c +{from} \"$a\" | head -c {most} | base64 | tr -d '\\n\\r'); printf '{{\"piece\":\"%s\"}}\\n' \"$b\"",
        a = sh_quote(archive),
        from = at + 1,
    )
}

/// SHA-256 as lowercase hex.
pub(crate) fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Brings back what a job's command made (`asked.pull`) from its sandbox
/// `id` to the hub (`pull_to`): packed there ([`pull_pack_line`], the
/// paths as its arguments), read a piece at a time in base64, each piece
/// written and hashed as it comes, and checked whole against the size and
/// SHA-256 the sandbox said. The pack is removed there however it went
/// (a sandbox kept keeps none of it), and what was written here when it
/// failed. What it says once done; else how the job comes out.
async fn pull_back(run: &JobRun, id: &str, stop: &mut tokio::sync::watch::Receiver<bool>, hidden: &[&str]) -> Result<String, Came> {
    let (Some(pull), Some(to)) = (&run.asked.pull, &run.pull_to) else {
        return Err(Came::PullFailed("the hub has nowhere to keep what it brings back".into()));
    };
    let archive = run.pulled();
    // The hub's disk turn first, held (in `held`) until its runner removes
    // what it wrote: waiting for it, the job may be stopped.
    // One deadline for all of it, the wait for a disk turn too: the time to
    // live a sandbox is given past its job covers exactly this much.
    let until = tokio::time::Instant::now() + PULL_WITHIN;
    if let Some(spool) = &run.pull_spool {
        match halting((spool.take)(stop.clone()), stop, until).await {
            Ok(Ok(turn)) => *spool.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(turn),
            Ok(Err(None)) | Err(Halt::Stopped) => return Err(Came::Halted(Halt::Stopped)),
            Ok(Err(Some(why))) => return Err(Came::PullFailed(format!("the hub had no room for them: {why}"))),
            Err(Halt::TimedOut) => return Err(Came::PullFailed(format!("the hub had no room for them within {} minutes", PULL_WITHIN.as_secs() / 60))),
        }
    }
    let clean = format!("rm -f -- {a} {a}.list {a}.list.bad", a = sh_quote(&archive));
    let got = pull_back_into(run, id, &pull.paths, &archive, to, until, stop, hidden).await;
    let _ = call_env(&run.program, &["exec", "--", id, "sh", "-c", clean.as_str()], &run.env, &timed(EXEC_WITHIN), EXEC_WITHIN, None).await;
    if got.is_err() {
        let _ = tokio::fs::remove_file(to).await;
    }
    got
}

#[allow(clippy::too_many_arguments)]
async fn pull_back_into(run: &JobRun, id: &str, paths: &[String], archive: &str, to: &Path, until: tokio::time::Instant, stop: &mut tokio::sync::watch::Receiver<bool>, hidden: &[&str]) -> Result<String, Came> {
    use sha2::Digest;
    use tokio::io::AsyncWriteExt;
    let exec = |script: String, args: &[String], within: Duration| job_exec(run, id, script, None, within, args.to_vec());
    let halted = |halt: Halt| match halt {
        Halt::Stopped => Came::Halted(Halt::Stopped),
        Halt::TimedOut => Came::PullFailed(format!("it took more than {} minutes", PULL_WITHIN.as_secs() / 60)),
    };
    let packed = halting(exec(pull_pack_line(archive, pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST), paths, UPLOAD_WITHIN), stop, until).await.map_err(halted)?;
    let (size, sha) = match packed {
        Ok(c) if c.code == Some(0) => pull_pack_said(&c.stdout).ok_or_else(|| Came::PullFailed("its sandbox packed them and did not say how large".into()))?,
        Ok(c) => return Err(Came::PullFailed(said("packing them", &c, hidden))),
        Err(why) => return Err(Came::PullFailed(format!("packing them: {why}"))),
    };
    if size > pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST {
        return Err(Came::PullFailed(format!("they pack to {} MiB, past the {} MiB brought back", size.div_ceil(1024 * 1024), pill_proto::sandbox_jobs::SANDBOX_ARCHIVE_MOST / (1024 * 1024))));
    }
    if let Some(folder) = to.parent() {
        let _ = tokio::fs::create_dir_all(folder).await;
    }
    let mut file = tokio::fs::File::create(to).await.map_err(|err| Came::PullFailed(format!("the hub could not keep what it brings back: {err}")))?;
    let mut hash = sha2::Sha256::new();
    // The most one read asks for: `read_cap`, lowered for good where the
    // provider cut an answer; `most`, lowered for a while after a read
    // failed, and grown back to `read_cap` once reads answer again.
    let mut read_cap = run.read_most.max(READ_LEAST);
    let (mut at, mut most, mut fails, mut unanswered) = (0u64, read_cap, 0u32, 0u32);
    while at < size {
        let asked = most.min(usize::try_from(size - at).unwrap_or(usize::MAX));
        let read = halting(exec(pull_read_line(archive, at, asked), &[], EXEC_WITHIN), stop, until).await.map_err(halted)?;
        // A piece that came back cut, or a read that failed for good (no
        // wait gets past it), or one that may pass ([`Trouble`]).
        let piece = match read {
            Ok(c) if c.code == Some(0) && c.out["gone"] == true => return Err(Came::PullFailed("its pack in the sandbox was gone before it was read whole".into())),
            Ok(c) if c.code == Some(0) => c.out["piece"].as_str().and_then(|b| crate::pictures::base64_decode(b).ok()).filter(|b| !b.is_empty()).ok_or_else(|| ("a piece came back cut".to_owned(), None)),
            Ok(c) => Err((said("reading them", &c, hidden), Some(Trouble::of_called(&c)))),
            Err(why) => {
                let trouble = Trouble::of_unanswered(&why);
                Err((why, Some(trouble)))
            }
        };
        match piece {
            Ok(bytes) => {
                let bytes = &bytes[..bytes.len().min(asked)];
                file.write_all(bytes).await.map_err(|err| Came::PullFailed(format!("the hub could not keep what it brings back: {err}")))?;
                hash.update(bytes);
                at += bytes.len() as u64;
                (fails, unanswered) = (0, 0);
                most = (most * 2).min(read_cap);
            }
            // Cut by the provider's own limit: asked for less from now on.
            Err((why, None)) => {
                fails += 1;
                if fails >= PULL_READ_TRIES && most <= READ_LEAST {
                    return Err(Came::PullFailed(format!("reading them failed {fails} times in a row: {why}")));
                }
                read_cap = (most / 2).max(READ_LEAST);
                most = read_cap;
            }
            // Not answered in time, or too busy to: asked again, for less
            // for a while, after a pause that grows, unless its sandbox is
            // gone or stopped for good; bounded by its time (`until`) and
            // a most of tries.
            Err((why, Some(trouble))) if trouble.transient() => {
                unanswered += 1;
                fails += 1;
                if unanswered >= PULL_UNANSWERED_MOST {
                    return Err(Came::PullFailed(format!("reading them failed {unanswered} times in a row: {why}")));
                }
                match halting(job_sandbox_state(run, id), stop, until).await.map_err(halted)? {
                    Ok(state) if state == "not_found" => return Err(Came::PullFailed(format!("its sandbox disappeared while they were read: {why}"))),
                    Ok(state) if state == "stopped" && !trouble.pausing => return Err(Came::PullFailed(format!("its sandbox stopped while they were read: {why}"))),
                    _ => {}
                }
                most = (most / 2).max(READ_LEAST);
                let pause = (run.look_every.max(Duration::from_millis(10)) * 2u32.pow(unanswered.min(5))).min(Duration::from_secs(15));
                halting(tokio::time::sleep(pause), stop, until).await.map_err(halted)?;
            }
            Err((why, Some(_))) => {
                fails += 1;
                if fails >= PULL_READ_TRIES && most <= READ_LEAST {
                    return Err(Came::PullFailed(format!("reading them failed {fails} times in a row: {why}")));
                }
                // Asked again for less: a large answer is the likelier to
                // be lost on its way.
                most = (most / 2).max(READ_LEAST);
            }
        }
    }
    file.flush().await.map_err(|err| Came::PullFailed(format!("the hub could not keep what it brings back: {err}")))?;
    let got = hex(&hash.finalize());
    if got != sha {
        return Err(Came::PullFailed("what was read is not what its sandbox packed (its SHA-256 differs)".into()));
    }
    Ok(format!("fetched {} ({:.1} MiB) from {id} to the hub", paths.join(", "), size as f64 / (1024.0 * 1024.0)))
}

/// The most files a pull brings back.
pub const PULL_FILES_MOST: u64 = 100_000;

/// What a pulled archive held, made again by the hub: how many files, how
/// many bytes they unpack to, and the new archive's size and SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PulledArchive {
    pub files: u64,
    pub unpacked: u64,
    pub size: u64,
    pub sha: String,
}

/// The most bytes of one long name (GNU `L`) or extended header (PAX
/// `x`, `g`) a pulled archive may carry: room for a name of
/// [`pill_proto::sandbox_jobs::PULL_PATH_MOST`] characters many times
/// over, and never what its header says it is past that (an archive may
/// say anything).
pub const PULL_HEADER_MOST: u64 = 8 * 1024;

/// How many bytes past what its files unpack to a pulled archive may
/// decompress to: each entry's header and padding, and a few headers
/// besides theirs.
fn pull_slack(files_most: u64) -> u64 {
    (files_most + 64) * (1024 + PULL_HEADER_MOST)
}

/// What a remake of a pulled archive ends with once its job is stopped.
const PULL_STOPPED: &str = "the job was stopped";

/// A reader of what a pulled archive decompresses to that fails once more
/// than `most` bytes came out of it (a gzip bomb, or bodies an unpack
/// skips), and once the job's stop is asked (looked at every read).
struct Bounded<R, S> {
    inner: R,
    read: u64,
    most: u64,
    stopped: S,
}

impl<R: std::io::Read, S: Fn() -> bool> std::io::Read for Bounded<R, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // Never `Interrupted`: `read_exact`, `read_to_end` and `io::copy`
        // all read again on it, so a stop would never end them.
        if (self.stopped)() {
            return Err(std::io::Error::other(PULL_STOPPED));
        }
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        if self.read > self.most {
            return Err(std::io::Error::other(format!("it decompresses past {} MiB", self.most / (1024 * 1024))));
        }
        Ok(n)
    }
}

/// Makes the archive a job brought back (`from`, as its sandbox packed it)
/// again at `to`, as the hub hands it to the thread's machine, where it
/// lands in `dest` (as named; none: the folder the thread works in, which
/// its machine checks). It is the boundary a sandbox's archive crosses, so
/// nothing in it is taken on its word:
///
/// - what it decompresses to is counted as it is read
///   ([`Bounded`]): past [`pill_proto::sandbox_jobs::PULL_UNPACKED_MOST`]
///   and its headers' room, it fails, however it was made (bodies skipped
///   count too); and it stops once `stopped` says the job was stopped;
/// - its entries are read raw: a long name (GNU `L`) or an extended header
///   (PAX `x`, `g`) is read only when its header says it is at most
///   [`PULL_HEADER_MOST`] bytes, else it fails, so no header makes the hub
///   hold more; a long link name (GNU `K`) fails it (no link comes back);
///   a PAX `size` fails it (no file that large comes back);
/// - each regular file comes back by a name that is relative, inside the
///   folder it lands in as written, on one line with no control character
///   or backslash ([`pulled_name`]), and never one a save may not write
///   ([`pill_proto::wire::write_path_refused`]), as itself and, where the
///   folder it lands in is named, as `dest/<name>`; its mode `0755` where
///   any execute bit was set, else `0644`, with no owner. Folders are left
///   to be made as files need them.
///
/// Anything else (a link, a hard link, a device, a pipe, a sparse file), a
/// name twice, past [`PULL_FILES_MOST`] files or the most bytes unpacked,
/// fails it whole: nothing of it is handed on. A sandbox packs regular
/// files alone ([`pull_pack_line`]), so any of those means the archive is
/// not what it should be.
pub fn remake_pulled(from: &Path, to: &Path, dest: Option<&str>, stopped: impl Fn() -> bool) -> Result<PulledArchive, String> {
    remake_pulled_within(from, to, dest, pill_proto::sandbox_jobs::PULL_UNPACKED_MOST, PULL_FILES_MOST, stopped)
}

/// As [`remake_pulled`], within `most` bytes unpacked and `files_most`
/// files.
fn remake_pulled_within(from: &Path, to: &Path, dest: Option<&str>, most: u64, files_most: u64, stopped: impl Fn() -> bool) -> Result<PulledArchive, String> {
    use sha2::Digest;
    use std::io::{Read, Write};
    let input = std::fs::File::open(from).map_err(|err| format!("the hub could not read what it brought back: {err}"))?;
    let bounded = Bounded { inner: flate2::read::GzDecoder::new(std::io::BufReader::new(input)), read: 0, most: most.saturating_add(pull_slack(files_most)), stopped };
    let mut archive = tar::Archive::new(bounded);
    let output = std::fs::File::create(to).map_err(|err| format!("the hub could not write what it brought back: {err}"))?;
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(std::io::BufWriter::new(output), flate2::Compression::default()));
    builder.mode(tar::HeaderMode::Deterministic);
    let (mut files, mut unpacked) = (0u64, 0u64);
    let mut seen = std::collections::HashSet::new();
    // The name the next entry goes by, where a long name or a PAX `path`
    // said it.
    let mut named: Option<Vec<u8>> = None;
    // A stop, however the tar reader wraps it, is said as a stop.
    let read_err = |err: std::io::Error| if err.to_string().contains(PULL_STOPPED) { PULL_STOPPED.to_owned() } else { format!("it could not be read whole: {err}") };
    let entries = archive.entries().map_err(read_err)?.raw(true);
    for entry in entries {
        let mut entry = entry.map_err(read_err)?;
        let kind = entry.header().entry_type();
        let body = entry.header().entry_size().map_err(|err| format!("a header in it could not be read: {err}"))?;
        // A header body the hub reads: small, or refused.
        let small = |entry: &mut tar::Entry<_>| -> Result<Vec<u8>, String> {
            if body > PULL_HEADER_MOST {
                return Err(format!("a header in it is {body} bytes, past the {PULL_HEADER_MOST} one may be"));
            }
            let mut held = Vec::with_capacity(body as usize);
            entry.take(PULL_HEADER_MOST).read_to_end(&mut held).map_err(read_err)?;
            Ok(held)
        };
        match kind {
            tar::EntryType::GNULongName => {
                let mut name = small(&mut entry)?;
                while name.last() == Some(&0) {
                    name.pop();
                }
                named = Some(name);
                continue;
            }
            tar::EntryType::XHeader => {
                for (key, value) in pax_records(&small(&mut entry)?)? {
                    match key.as_slice() {
                        b"path" => named = Some(value),
                        b"size" | b"linkpath" | b"GNU.sparse.name" | b"GNU.sparse.major" | b"GNU.sparse.size" => {
                            return Err(format!("an extended header in it sets `{}`, which nothing brought back does", String::from_utf8_lossy(&key)))
                        }
                        _ => {}
                    }
                }
                continue;
            }
            tar::EntryType::XGlobalHeader => {
                small(&mut entry)?;
                continue;
            }
            tar::EntryType::GNULongLink => return Err("it names a link (GNU long link name): only files come back".into()),
            _ => {}
        }
        let raw = match named.take() {
            Some(name) => std::path::PathBuf::from(String::from_utf8(name).map_err(|_| "a name in it is not UTF-8".to_owned())?),
            None => entry.path().map_err(|err| format!("a name in it could not be read: {err}"))?.into_owned(),
        };
        let shown = raw.to_string_lossy().escape_debug().to_string();
        // Folders are made as files need them; their bodies, if any, are
        // read through (and counted) as the next entry is.
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(format!("`{shown}` is not a file (only files come back)"));
        }
        let name = pulled_name(&raw).map_err(|why| format!("`{shown}` is not a name a file brought back may have: {why}"))?;
        if let Some(why) = pill_proto::wire::write_path_refused(&name) {
            return Err(format!("`{shown}` is never written on a thread's machine: {why}"));
        }
        if let Some(dest) = dest {
            let at = format!("{}/{name}", dest.trim_end_matches('/'));
            if let Some(why) = pill_proto::wire::write_path_refused(&at) {
                return Err(format!("`{}` is never written on a thread's machine: {why}", at.escape_debug()));
            }
        }
        if !seen.insert(name.clone()) {
            return Err(format!("`{shown}` is in it twice"));
        }
        files += 1;
        unpacked = unpacked.saturating_add(body);
        if files > files_most || unpacked > most {
            return Err(format!("it holds more than {files_most} files or unpacks past {} MiB", most / (1024 * 1024)));
        }
        let mode = if entry.header().mode().unwrap_or(0) & 0o111 != 0 { 0o755 } else { 0o644 };
        let mtime = entry.header().mtime().unwrap_or(0);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(body);
        header.set_mode(mode);
        header.set_mtime(mtime);
        // Exactly its size, read through: a shorter body fails the copy.
        let mut data = (&mut entry).take(body);
        builder.append_data(&mut header, &name, &mut data).map_err(|err| if err.to_string().contains(PULL_STOPPED) { PULL_STOPPED.to_owned() } else { format!("`{shown}` could not be packed again: {err}") })?;
    }
    if named.is_some() {
        return Err("it ends on a long name or extended header naming no file".into());
    }
    let mut out = builder.into_inner().and_then(|gz| gz.finish()).map_err(|err| format!("it could not be packed again: {err}"))?;
    out.flush().map_err(|err| format!("it could not be packed again: {err}"))?;
    drop(out);
    let mut made = std::fs::File::open(to).map_err(|err| format!("the hub could not read what it packed again: {err}"))?;
    let (mut hash, mut size, mut buf) = (sha2::Sha256::new(), 0u64, vec![0u8; 64 * 1024]);
    loop {
        let n = made.read(&mut buf).map_err(|err| format!("the hub could not read what it packed again: {err}"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        size += n as u64;
    }
    Ok(PulledArchive { files, unpacked, size, sha: hex(&hash.finalize()) })
}

/// One record of a PAX extended header: its key and its value.
type PaxRecord = (Vec<u8>, Vec<u8>);

/// The records of a PAX extended header (`<len> <key>=<value>\n` each),
/// as its bytes say them; refused when one is not so written.
fn pax_records(body: &[u8]) -> Result<Vec<PaxRecord>, String> {
    let bad = || "an extended header in it is not one".to_owned();
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() && rest.iter().any(|b| *b != 0) {
        let space = rest.iter().position(|b| *b == b' ').ok_or_else(bad)?;
        let len: usize = std::str::from_utf8(&rest[..space]).ok().and_then(|n| n.parse().ok()).ok_or_else(bad)?;
        if len <= space + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return Err(bad());
        }
        let record = &rest[space + 1..len - 1];
        let eq = record.iter().position(|b| *b == b'=').ok_or_else(bad)?;
        out.push((record[..eq].to_vec(), record[eq + 1..].to_vec()));
        rest = &rest[len..];
    }
    Ok(out)
}

/// A name in a pulled archive as it is written on the thread's machine:
/// its parts joined by `/`, a leading `./` dropped; or why it is refused:
/// it is not relative and inside as written, or a part is empty, holds a
/// control character or a backslash, or is not UTF-8. Refused too, on every
/// system, when a part is not the name it reads as on Windows, where that machine
/// may be ([`pill_proto::sandbox_jobs::pull_path_ok`]): a drive or a hidden
/// stream (`:`), a character Windows reserves, a trailing dot or space
/// (`.git./hooks` is `.git/hooks` there), or a device (`NUL.txt`).
fn pulled_name(path: &Path) -> Result<String, String> {
    use std::path::Component;
    // Looked for in the whole name first: Windows parts a path at a
    // backslash, so none of its parts would hold it, and `a\b` would be
    // taken for `a/b`.
    if path.to_str().ok_or("it is not UTF-8")?.contains('\\') {
        return Err("it holds a backslash".into());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir if parts.is_empty() => {}
            Component::Normal(name) => {
                let name = name.to_str().ok_or("it is not UTF-8")?;
                if name.chars().any(char::is_control) {
                    return Err("it holds a control character".into());
                }
                parts.push(name);
            }
            _ => return Err("it is not inside the folder it was packed in".into()),
        }
    }
    let name = parts.join("/");
    // Its reason starts with the name, which the caller says already.
    let itself = format!("`{}` ", name.escape_debug());
    pill_proto::sandbox_jobs::pull_path_ok(&name).map_err(|why| why.strip_prefix(&itself).map_or_else(|| why.clone(), |rest| format!("it {rest}")))?;
    Ok(name)
}

/// What a job says of the sandbox it kept: where its provider takes no
/// time to live, nothing ends one it made, so it says how it is ended:
/// stopped (`sandbox.stop`) where the provider offers that, else destroyed
/// at the provider.
fn kept_line(run: &JobRun, id: &str, made: bool) -> String {
    if !made || run.create.iter().any(|o| o == "ttl") {
        return format!("kept {id}");
    }
    let ended = if run.stop_action { format!("it is stopped (`sandbox.stop`) or destroyed at {}", run.provider) } else { format!("it is destroyed at {}", run.provider) };
    format!("kept {id}; {} sets it no time to live, so it runs until {ended}", run.provider)
}

/// Runs `script` in a job's sandbox `id` (`exec`), its `args` after it
/// (`"$@"`), given `stdin`, the plugin told its time ([`TIMEOUT_VAR`]).
async fn job_exec(run: &JobRun, id: &str, script: String, stdin: Option<Vec<u8>>, within: Duration, args: Vec<String>) -> Result<Called, String> {
    let mut all: Vec<String> = vec!["exec".into(), "--".into(), id.to_owned(), "sh".into(), "-c".into(), script, "pill".into()];
    all.extend(args);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    call_env(&run.program, &all, &run.env, &timed(within), within, stdin).await
}

/// The moment between two `status` looks before a job's command starts
/// ([`drive`]): `look_every`, and longer after each of `blips` that failed
/// in a row, as a piece sent again waits ([`upload_part`]), at most 5 s
/// (or `look_every` if longer).
fn status_pause(look_every: Duration, blips: u32) -> Duration {
    let every = look_every.max(Duration::from_millis(10));
    if blips > 0 {
        (every * 2 * blips).min(Duration::from_secs(5)).max(every)
    } else {
        every
    }
}

/// From a sandbox there to how its command ended: running, sent the
/// folder, started, and looked at until it exited. How far it got
/// ([`StartPhase`]): once its start was asked it may run, and is ended when
/// the job is let go.
#[allow(clippy::too_many_arguments)]
async fn drive(run: &JobRun, id: &str, made: bool, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant, hidden: &[&str], upload: Option<&Upload<'_>>) -> (StartPhase, Came) {
    use pill_proto::wire::JobStream;
    use tokio::io::AsyncReadExt;
    let exec = |script: String, stdin: Option<Vec<u8>>, within: Duration, args: Vec<String>| job_exec(run, id, script, stdin, within, args);
    // Running. A sandbox it reuses (kept, named) whose provider takes a
    // time to live has its auto-stop moved to the job's time
    // ([`JobRun::desired_ttl_s`], told `resume` in [`TTL_VAR`]): on its
    // wake, else once it is found running, so a kept sandbox's own
    // auto-stop never stops it under the job.
    let keeps_alive = !made && run.resumes && run.create.iter().any(|t| t == "ttl");
    let resume_env = |within: Duration| {
        let mut extra = vec![(TIMEOUT_VAR, within.as_secs().to_string())];
        if keeps_alive {
            extra.push((TTL_VAR, run.desired_ttl_s().to_string()));
        }
        extra
    };
    let mut running_by = tokio::time::Instant::now() + run.running_within;
    let mut woken = false;
    // Its auto-stop moved by a `resume` that answered `running`.
    let mut ttl_extended = false;
    // Keep-alive `resume`s asked of it once it ran: two at most, the
    // second only after the first answered `starting` and it ran again.
    let mut keep_alive_tries: u8 = 0;
    // Its `status` asked in a row and failed, each in a way a moment's
    // wait may get past: asked again, a little later each time, until
    // [`STATUS_TRIES`] or its `running_by`; any answer starts it over.
    let mut blips: u32 = 0;
    loop {
        // How a look that failed failed: one its sandbox only did not
        // answer is told from one refused ([`Trouble`]).
        let (looked, trouble) = match halting(call(&run.program, &["status", "--", id], &run.env, CALL_WITHIN), stop, until).await {
            Ok(Ok(called)) => {
                let trouble = Trouble::of_called(&called);
                (answer(called, "status"), trouble)
            }
            Ok(Err(why)) => {
                let trouble = Trouble::of_unanswered(&why);
                (Err(why), trouble)
            }
            Err(halt) => return (StartPhase::BeforeStart, Came::Halted(halt)),
        };
        match looked.as_ref().map(|o| o["state"].as_str().unwrap_or("")) {
            // Running, its auto-stop not yet moved: a keep-alive `resume`,
            // best-effort. One that fails never stops a sandbox that runs,
            // and is never asked again.
            Ok("running") if keeps_alive && !ttl_extended && keep_alive_tries < 2 => {
                keep_alive_tries += 1;
                let kept = match halting(call_env(&run.program, &["resume", "--", id], &run.env, &resume_env(CALL_WITHIN), CALL_WITHIN, None), stop, until).await {
                    Ok(called) => called.and_then(|c| answer(c, "resume")),
                    Err(halt) => return (StartPhase::BeforeStart, Came::Halted(halt)),
                };
                match kept.as_ref().map(|o| o["state"].as_str().unwrap_or("")) {
                    // Waking after all: waited for until it runs, then
                    // asked once more (its auto-stop moves once it runs).
                    Ok("starting") => running_by = tokio::time::Instant::now() + run.running_within,
                    // `running`: its auto-stop moved. Anything else, or a
                    // failure: never asked again, and the job goes on.
                    _ => break,
                }
            }
            Ok("running") => break,
            Ok("starting") if tokio::time::Instant::now() < running_by => {}
            Ok("starting") => return (StartPhase::BeforeStart, Came::transient_failed(format!("the sandbox was not running within {} s", run.running_within.as_secs()))),
            // A sandbox named for it (kept, then asleep: auto-standby, or
            // paused) is woken first where its provider wakes one, once.
            Ok("stopped") if !made && run.resumes && !woken => {
                woken = true;
                printed(JobStream::Stderr, format!("sandbox: {id} is stopped; waking it (running processes, /tmp, and provider-excluded caches like ~/.cache may reset)\n"));
                let within = RESUME_WITHIN;
                let resumed = match halting(call_env(&run.program, &["resume", "--", id], &run.env, &resume_env(within), within, None), stop, until).await {
                    Ok(called) => called.and_then(|c| answer(c, "resume")),
                    Err(halt) => return (StartPhase::BeforeStart, Came::Halted(halt)),
                };
                match resumed {
                    Err(why) => return (StartPhase::BeforeStart, Came::failed(format!("the sandbox is stopped and could not be woken: {}", redact_token(&why)))),
                    // Woken and running: its auto-stop moved as it woke.
                    Ok(out) => ttl_extended |= out["state"].as_str() == Some("running"),
                }
                running_by = tokio::time::Instant::now() + run.running_within;
            }
            // Woken, and still said stopped for a moment while it wakes:
            // waited for, as a sandbox starting is, until its time runs out.
            Ok("stopped") if woken && tokio::time::Instant::now() < running_by => {}
            // Woken, and still stopped once its time ran out: the wake that
            // never came, never read as a sandbox no one woke.
            Ok("stopped") if woken => return (StartPhase::BeforeStart, Came::transient_failed(format!("the sandbox was woken but did not reach running within {} s", run.running_within.as_secs()))),
            Ok("stopped") => return (StartPhase::BeforeStart, Came::failed("the sandbox is stopped".into())),
            Ok(other) => return (StartPhase::BeforeStart, Came::failed(format!("the sandbox is `{other}`, not running"))),
            Err(why) if trouble.transient() => {
                blips += 1;
                // A sandbox made for the job (kept or not), with too little
                // of the job's own time left (`until`) for the pause and
                // another look that may take all its [`CALL_WITHIN`]:
                // given up now, so a fresh sandbox (with its own time) may
                // take the job ([`JobEnd::retry_fresh`]) rather than the
                // job timing out on this one. Only such a one fails over:
                // a sandbox the job was given is asked again within its
                // tries, as no fresh one may take the job.
                let now = tokio::time::Instant::now();
                let short = made && until.saturating_duration_since(now) < CALL_WITHIN + status_pause(run.look_every, blips);
                if blips >= STATUS_TRIES || now >= running_by || short {
                    let why = match (blips > 1, short && blips < STATUS_TRIES && now < running_by) {
                        (true, true) => format!("{why} (tried {blips} times; too little time left to ask again)"),
                        (false, true) => format!("{why} (too little time left to ask again)"),
                        (true, false) => format!("{why} (tried {blips} times)"),
                        (false, false) => why.clone(),
                    };
                    return (StartPhase::BeforeStart, Came::transient_failed(why));
                }
            }
            Err(why) => return (StartPhase::BeforeStart, Came::failed(why.clone())),
        }
        // Any answer starts the count of failures in a row over.
        if looked.is_ok() {
            blips = 0;
        }
        if let Err(halt) = halting(tokio::time::sleep(status_pause(run.look_every, blips)), stop, until).await {
            return (StartPhase::BeforeStart, Came::Halted(halt));
        }
    }
    // The folder's archive, read a piece at a time and sent in base64, and
    // the prune script after it: one deadline for both, by the archive's
    // size ([`JobRun::upload_within`]), never past the job's. A sandbox the
    // job was given that stalls past it fails early all the same, said so,
    // though it never fails over ([`UploadPace::fails_over`]).
    let sent = run.folder.as_ref().map(|_| run.sent());
    let prune_script = upload.and_then(|u| u.prune.as_ref());
    let size = match &run.folder {
        Some(folder) => tokio::fs::metadata(folder).await.ok().map(|m| m.len()),
        None => None,
    };
    let budget = run.upload_within(size.unwrap_or(0) + prune_script.map_or(0, |s| s.len() as u64));
    let mut pace = UploadPace { until: (tokio::time::Instant::now() + budget).min(until), budget, fails_over: made, retries: 0, sent: 0, size, printed };
    if let (Some(folder), Some(sent)) = (&run.folder, &sent) {
        let mut file = match tokio::fs::File::open(folder).await {
            Ok(file) => file,
            Err(err) => return (StartPhase::BeforeStart, Came::Unsent(format!("the folder's archive could not be read: {err}"))),
        };
        let mut total = 0u64;
        let mut piece = vec![0u8; UPLOAD_PIECE];
        let mut part = 0usize;
        // When it last said how far it got, and at how many bytes.
        let (mut said_at, mut said_when) = (0u64, tokio::time::Instant::now());
        loop {
            // A whole piece, unless the file ends first.
            let mut filled = 0;
            while filled < piece.len() {
                match file.read(&mut piece[filled..]).await {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(err) => return (StartPhase::BeforeStart, Came::Unsent(format!("the folder's archive could not be read: {err}"))),
                }
            }
            if filled == 0 {
                break;
            }
            let text = crate::pictures::base64_encode(&piece[..filled]).into_bytes();
            if let Err(came) = upload_part(run, id, part, &upload_part_path(sent, part), text, "sending the folder", hidden, stop, until, &mut pace).await {
                return (StartPhase::BeforeStart, came);
            }
            total += filled as u64;
            pace.sent = total;
            // How far it got, while more is left (never for one piece).
            if let Some(size) = size.filter(|&size| total < size && (total - said_at >= UPLOAD_PROGRESS_BYTES || said_when.elapsed() >= UPLOAD_PROGRESS_EVERY)) {
                let mib = |b: u64| b as f64 / (1024.0 * 1024.0);
                printed(JobStream::Stderr, format!("sandbox: sending folder ({:.1} MiB / {:.1} MiB)\n", mib(total), mib(size)));
                (said_at, said_when) = (total, tokio::time::Instant::now());
            }
            part += 1;
            if filled < piece.len() {
                break;
            }
        }
        printed(JobStream::Stderr, format!("sandbox: sent the folder ({:.1} MiB)\n", total as f64 / (1024.0 * 1024.0)));
        // All sent: a stall from here on (its prune script) says no
        // folder's progress beside it.
        pace.size = None;
    }
    // The script that removes what the folder sent there before held and
    // this one does not, sent the same way, run before the folder is
    // unpacked.
    let prune = prune_script.map(|_| run.prune());
    if let (Some(script), Some(to)) = (prune_script, &prune) {
        for (n, piece) in script.as_bytes().chunks(UPLOAD_PIECE).enumerate() {
            let text = crate::pictures::base64_encode(piece).into_bytes();
            if let Err(came) = upload_part(run, id, n, &upload_part_path(to, n), text, "sending what to remove", hidden, stop, until, &mut pace).await {
                return (StartPhase::BeforeStart, came);
            }
        }
    }
    // From its start on, the work folder may hold what was there before
    // and what this folder adds: noted so before it is asked, so a hub
    // that restarts (or a start never confirmed) never forgets a file.
    // Its end narrows what is noted only when nothing was noted since its
    // prune was computed ([`Ledger::note_upload_start`]).
    if let Some(upload) = upload {
        if let Some(started) = upload.ledger.note_upload_start(&run.provider_id, id, &upload.curr, upload.seen_gen) {
            let _ = upload.started.set(started);
        }
    }
    // Stopped, or out of time, by now (as the last of its folder was sent):
    // let go here, its start never asked, so the sandbox about to be
    // destroyed is never told as the one it keeps.
    if *stop.borrow() {
        return (StartPhase::BeforeStart, Came::Halted(Halt::Stopped));
    }
    if tokio::time::Instant::now() >= until {
        return (StartPhase::BeforeStart, Came::Halted(Halt::TimedOut));
    }
    // The point of no return: from here on its start is asked whatever
    // comes, so it never fails over nor is run in a fresh sandbox, and the
    // sandbox made for it that it keeps is this one. Its runner is told so
    // now, before its command can run.
    if made && !run.asked.destroys() {
        if let Some(on_kept) = &run.on_kept {
            on_kept(id.to_owned()).await;
        }
    }
    // Noted in the hub's journal right before its start is asked: a hub
    // that restarts from here on finds it in its sandbox again (or finds it
    // never started there), and reads on where it was ([`ActiveJobs`]).
    if let Some(active) = &run.active {
        active.journal.put(ActiveJob { sandbox_id: id.to_owned(), made, phase: ActivePhase::Running, deadline_epoch_ms: epoch_ms_at(until), read: ReadFrom::default(), ..active.entry.clone() });
    }
    // Started on its own, unpacking the folder first. From the moment it is
    // asked it may run, whatever its answer says.
    let given = (!run.secret_env.is_empty()).then(|| env_file(&run.secret_env));
    if let Some(asked) = &run.start_asked {
        asked.store(true, std::sync::atomic::Ordering::Release);
    }
    let started_at = tokio::time::Instant::now();
    let baseline = match halting(exec(start_line_inner(&run.dir(), &run.command, sent.as_deref(), prune.as_deref(), &run.plain_env, given.is_some()), given, EXEC_WITHIN, Vec::new()), stop, until).await {
        Ok(Ok(c)) if c.code == Some(0) && c.out["started"] == true => StartBaseline::read(started_at, &c.out),
        Ok(Ok(c)) => return (StartPhase::StartAsked, Came::failed(said("starting the command", &c, hidden))),
        Ok(Err(why)) => return (StartPhase::StartAsked, Came::failed(format!("starting the command: {why}"))),
        Err(halt) => return (StartPhase::StartAsked, Came::Halted(halt)),
    };
    match upload {
        Some(u) if u.stale > 0 => printed(JobStream::Stderr, format!("sandbox: pruning {} stale file(s) from previous upload\n", u.stale)),
        Some(u) if u.prev.is_none() && !made => printed(JobStream::Stderr, format!("sandbox: warning: no prior upload manifest for {}; files deleted since an earlier upload may still remain\n", redact(id, hidden))),
        _ => {}
    }
    // Started: the sandbox has the folder (it unpacks it itself) and the job
    // never fails over past here, so the hub's copy is let go now rather
    // than held through a long run.
    if run.remove_folder_after_start {
        if let Some(folder) = &run.folder {
            let _ = tokio::fs::remove_file(folder).await;
        }
    }
    drive_looks(run, id, made, Some(&baseline), printed, stop, until, hidden, &ReadFrom::default(), false).await
}

/// How long a job the hub reattached to past its deadline is looked at
/// once more, to find whether it exited meanwhile, before it is stopped.
const LOOK_GRACE: Duration = Duration::from_secs(60);

/// Where a job's output is read on from ([`ReadFrom`]), told its runner
/// as each piece is shown (`read_to`, which notes it in the journal once
/// what was shown is kept); with none, noted in the journal at the end of
/// each look (`look_end`).
fn note_read(run: &JobRun, read: ReadFrom, look_end: bool) {
    if let Some(active) = &run.active {
        match &active.read_to {
            Some(sink) => sink(read),
            None if look_end => active.journal.update(&run.job, |noted| noted.read = read),
            None => {}
        }
    }
}

/// A job's command, started, looked at until it exited and all it printed
/// is read, from `read` on ([`ReadFrom`]: from its start, or from where a
/// hub that restarted left it). `past_deadline`: it is looked at once
/// (within [`LOOK_GRACE`]) and, unless it exited, stopped as out of time,
/// what it printed meanwhile read whole either way. `baseline`: what the
/// sandbox was as it started, none where the hub restarted since; `made`:
/// the sandbox was made for the job.
#[allow(clippy::too_many_arguments)]
async fn drive_looks(run: &JobRun, id: &str, made: bool, baseline: Option<&StartBaseline>, printed: &(dyn Fn(pill_proto::wire::JobStream, String) + Send + Sync), stop: &mut tokio::sync::watch::Receiver<bool>, until: tokio::time::Instant, hidden: &[&str], read: &ReadFrom, past_deadline: bool) -> (StartPhase, Came) {
    use pill_proto::wire::JobStream;
    let exec = |script: String, stdin: Option<Vec<u8>>, within: Duration, args: Vec<String>| job_exec(run, id, script, stdin, within, args);
    let until = if past_deadline { tokio::time::Instant::now() + LOOK_GRACE } else { until };
    // Looked at until it exited and all it printed is read: its log, in
    // the order it printed (`log_at`), or where it has none its stdout and
    // stderr each on its own (`out_at`, `err_at`); from where `read` says.
    let (mut log_at, mut out_at, mut err_at) = (read.log_at, read.out_at, read.err_at);
    let mut log_decoder = LogDecoder::resumed(&read.log_state);
    let mut progress = ReadProgress::from(read);
    let (mut out, mut err) = (Redactor::new(&run.hidden), Redactor::new(&run.hidden));
    // Shows what was held back; whether that left stderr at the end of a
    // line, where it showed any there.
    let flush = |out: &mut Redactor, err: &mut Redactor| -> Option<bool> {
        let mut err_nl = None;
        for (stream, r) in [(JobStream::Stdout, out), (JobStream::Stderr, err)] {
            let rest = r.push(&[], true);
            if !rest.is_empty() {
                if stream == JobStream::Stderr {
                    err_nl = Some(rest.ends_with('\n'));
                }
                printed(stream, rest);
            }
        }
        err_nl
    };
    // The job's own note of when its command was lost or died, and why, on
    // a line of its own (`err_nl`), and the failure it ends with.
    let gone = |what: &str, at_ms: i64, why: &str, err_nl: bool| {
        let apart = if err_nl { "" } else { "\n" };
        printed(JobStream::Stderr, told(&format!("{apart}sandbox: command {what} at {}: {why}\n", utc_second(at_ms)), hidden));
        (StartPhase::Running, Came::failed(told(why, hidden)))
    };
    let mut every = run.look_every;
    // The most a look reads of each stream: `read_cap`, lowered for good
    // where the provider cut an answer; `most`, lowered for a while after a
    // look failed, and grown back to `read_cap` once looks answer again.
    let mut read_cap = run.read_most.max(READ_LEAST);
    let mut most = read_cap;
    // Looks failed in a row, since when, and the longest wait between them;
    // and whether any look ever answered (a halt before one did is not
    // counted as the command having run).
    let mut fails = 0u32;
    let mut answered = false;
    let mut failing_since = tokio::time::Instant::now();
    let fail_for = run.looks_fail_for();
    let fail_every_most = LOOK_EVERY_MOST.max(run.look_every).min(run.look_every * 8);
    // Since when its provider has said the sandbox is not ready, and
    // whether the job said it waits: both only let go once a look answers,
    // so a status that reads `running` while looks are still refused
    // never makes the wait start over.
    let not_ready_for = run.look_every * NOT_READY_FOR;
    let mut not_ready_since: Option<tokio::time::Instant> = None;
    let mut noted_not_ready = false;
    // A sandbox said running (or paused, resuming by itself) whose looks
    // time out or find it too busy to answer: waited for as one not ready
    // is (from `not_ready_since`, as long), said once, and looked at less
    // often, so a busy sandbox is not asked more of while it catches up.
    let unresponsive_every = (run.look_every * 15).min(Duration::from_secs(15)).max(fail_every_most);
    let mut noted_unresponsive = false;
    // Whether the stderr shown so far ends a line: the job's own notes
    // start on one of their own, never glued to a line it was printing.
    let mut err_nl = true;
    loop {
        let asked = most;
        let looked = match halting(exec(look_line_with_log(&run.dir(), log_at, out_at, err_at, asked), None, EXEC_WITHIN, Vec::new()), stop, until).await {
            Ok(looked) => looked,
            // Looks failing, none answered yet, or answering again only by
            // status (no look has answered since): never a command seen to run.
            Err(halt) => {
                flush(&mut out, &mut err);
                return (if fails > 0 || !answered || not_ready_since.is_some() { StartPhase::LooksFailing } else { StartPhase::Running }, Came::Halted(halt));
            }
        };
        // An answer that came back cut, or not whole in its base64, is read
        // again in smaller pieces.
        // No `"log"` (a sandbox's tools from before it) reads as none.
        let decoded = |seen: &Value| -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
            let log = match seen.get("log") {
                None => Vec::new(),
                Some(log) => crate::pictures::base64_decode(log.as_str()?).ok()?,
            };
            let out = crate::pictures::base64_decode(seen["out"].as_str()?).ok()?;
            let err = crate::pictures::base64_decode(seen["err"].as_str()?).ok()?;
            Some((log, out, err))
        };
        let seen = match looked {
            Ok(c) if c.code == Some(0) && c.out.is_object() && (c.out["lost"] == true || decoded(&c.out).is_some()) => Ok(c.out),
            // Cut: read again at once, half as much. Only a look cut at the
            // least counts against the job, so every size is tried first.
            Ok(c) if c.code == Some(0) && most > READ_LEAST => {
                read_cap = (most / 2).max(READ_LEAST);
                most = read_cap;
                continue;
            }
            Ok(c) if c.code == Some(0) => Err((format!("its output came back cut, read {} KiB at a time", READ_LEAST / 1024), None, false, Trouble::default())),
            Ok(c) => {
                let code = plugin_error_code(&c);
                let transient = code.as_deref().is_some_and(|code| is_transient_not_ready(code, plugin_said(&c).as_deref().unwrap_or("")));
                Err((said("looking at the command", &c, hidden), code, transient, Trouble::of_called(&c)))
            }
            Err(why) => {
                let trouble = Trouble::of_unanswered(&why);
                Err((why, None, false, trouble))
            }
        };
        let seen = match seen {
            Ok(seen) => {
                // Answering again: looked at soon, and for more each time,
                // back up to what the provider takes.
                if fails > 0 {
                    every = run.look_every;
                }
                fails = 0;
                answered = true;
                not_ready_since = None;
                noted_not_ready = false;
                noted_unresponsive = false;
                most = (most * 2).min(read_cap);
                seen
            }
            Err((why, code, transient, trouble)) => {
                if fails == 0 {
                    failing_since = tokio::time::Instant::now();
                }
                fails += 1;
                let failing_for = failing_since.elapsed();
                let giving_up = fails >= LOOKS_FAIL_MOST && failing_for >= fail_for;
                // Refused as not ready or as not there, or about to be given
                // up: the sandbox's own state says whether it is worth
                // waiting for.
                let mut waits = false;
                let mut patient = false;
                if giving_up || code.as_deref().is_some_and(is_not_ready_code) || code.as_deref().is_some_and(is_not_found) {
                    let state = match halting(job_sandbox_state(run, id), stop, until).await {
                        Ok(state) => state,
                        Err(halt) => {
                            flush(&mut out, &mut err);
                            return (StartPhase::LooksFailing, Came::Halted(halt));
                        }
                    };
                    let mut note = |since: tokio::time::Instant| {
                        if !noted_not_ready {
                            let apart = if err_nl { "" } else { "\n" };
                            printed(JobStream::Stderr, format!("{apart}sandbox: waiting for {id} to be ready again\n"));
                            noted_not_ready = true;
                            err_nl = true;
                        }
                        since
                    };
                    match state.as_deref() {
                        // Starting again (boat.dev updating it, or one
                        // resuming): its status asked until it runs.
                        Ok("starting") => {
                            let since = note(*not_ready_since.get_or_insert(failing_since));
                            let mut wait = run.look_every;
                            loop {
                                if since.elapsed() >= not_ready_for {
                                    flush(&mut out, &mut err);
                                    return (StartPhase::Running, Came::failed(format!("the sandbox stayed not ready for {} s while the command ran: {why}", since.elapsed().as_secs())));
                                }
                                if let Err(halt) = halting(tokio::time::sleep(wait), stop, until).await {
                                    flush(&mut out, &mut err);
                                    return (StartPhase::LooksFailing, Came::Halted(halt));
                                }
                                wait = (wait * 2).min(fail_every_most);
                                let now = match halting(job_sandbox_state(run, id), stop, until).await {
                                    Ok(now) => now,
                                    Err(halt) => {
                                        flush(&mut out, &mut err);
                                        return (StartPhase::LooksFailing, Came::Halted(halt));
                                    }
                                };
                                match now.as_deref() {
                                    Ok("running") => break,
                                    Ok("stopped") => {
                                        flush(&mut out, &mut err);
                                        return (StartPhase::Running, Came::failed(format!("the sandbox stopped while the command ran: {why}")));
                                    }
                                    Ok("not_found") => {
                                        flush(&mut out, &mut err);
                                        return (StartPhase::Running, Came::failed(format!("the sandbox disappeared while the command ran: {why}")));
                                    }
                                    // Still starting, or its status not
                                    // answered for a moment: asked again.
                                    _ => {}
                                }
                            }
                            // Running again: looked at as before, its
                            // output read on from where it was.
                            fails = 0;
                            every = run.look_every;
                            continue;
                        }
                        // Paused while busy, and resuming by itself: its
                        // status may read stopped meanwhile.
                        Ok("running" | "stopped" | "paused") if trouble.pausing => patient = true,
                        Ok("stopped") => {
                            flush(&mut out, &mut err);
                            return (StartPhase::Running, Came::failed(format!("the sandbox stopped while the command ran: {why}")));
                        }
                        Ok("not_found") => {
                            flush(&mut out, &mut err);
                            return (StartPhase::Running, Came::failed(format!("the sandbox disappeared while the command ran: {why}")));
                        }
                        // Said running while its commands are refused as
                        // not ready for a while: waited for, a while longer.
                        Ok("running") if transient => {
                            let since = note(*not_ready_since.get_or_insert(failing_since));
                            if fails >= LOOKS_FAIL_MOST && since.elapsed() >= not_ready_for {
                                flush(&mut out, &mut err);
                                return (StartPhase::Running, Came::failed(format!("the sandbox stayed not ready for {} s while the command ran: {why}", since.elapsed().as_secs())));
                            }
                            waits = true;
                        }
                        // Said running while its looks time out, or find it
                        // too busy to answer.
                        Ok("running") if trouble.unresponsive => patient = true,
                        _ => {}
                    }
                }
                if patient {
                    let since = *not_ready_since.get_or_insert(failing_since);
                    if !noted_unresponsive {
                        let apart = if err_nl { "" } else { "\n" };
                        printed(JobStream::Stderr, format!("{apart}sandbox: {id} is busy/unresponsive; waiting for look to answer\n"));
                        noted_unresponsive = true;
                        err_nl = true;
                    }
                    if fails >= LOOKS_FAIL_MOST && since.elapsed() >= not_ready_for {
                        flush(&mut out, &mut err);
                        return (StartPhase::Running, Came::failed(format!("the sandbox stayed unresponsive for {} s while the command ran: {why}", since.elapsed().as_secs())));
                    }
                    waits = true;
                }
                if giving_up && !waits {
                    flush(&mut out, &mut err);
                    return (StartPhase::Running, Came::failed(format!("the command could not be looked at {fails} times in a row, over {} s: {why}", failing_for.as_secs())));
                }
                // Asked again later, for less: a large answer is the likelier
                // to be lost on its way. Only for a while: not `read_cap`.
                // A sandbox waited for as unresponsive, less often still.
                most = (most / 2).max(READ_LEAST);
                every = (every * 2).min(fail_every_most);
                let pause = if patient { unresponsive_every } else { every };
                if let Err(halt) = halting(tokio::time::sleep(pause), stop, until).await {
                    flush(&mut out, &mut err);
                    return (StartPhase::LooksFailing, Came::Halted(halt));
                }
                continue;
            }
        };
        if seen["lost"] == true {
            let at = crate::job_output::now_ms();
            err_nl = flush(&mut out, &mut err).unwrap_or(err_nl);
            return match post_mortem(run, id, stop, until).await {
                Ok(seen) => gone("lost", at, &diagnose_lost(baseline, made, &seen, &run.state_dir), err_nl),
                Err(halt) => (StartPhase::Running, Came::Halted(halt)),
            };
        }
        let (log_bytes, out_bytes, err_bytes) = decoded(&seen).unwrap_or_default();
        let (mut full, mut got) = (false, false);
        // What a stream printed, redacted by its own `Redactor`: a secret
        // split over two of stdout's pieces is whole again past stderr's
        // between them.
        let show = |stream: JobStream, bytes: &[u8], out: &mut Redactor, err: &mut Redactor, err_nl: &mut bool| {
            let shown = match stream {
                JobStream::Stdout => out.push(bytes, false),
                JobStream::Stderr => err.push(bytes, false),
            };
            if !shown.is_empty() {
                if stream == JobStream::Stderr {
                    *err_nl = shown.ends_with('\n');
                }
                printed(stream, shown);
            }
        };
        if !log_bytes.is_empty() {
            full |= log_bytes.len() >= asked;
            got = true;
            progress.mark(log_at, &log_decoder);
            let fed = log_decoder.feed_coalesced(log_at, &log_bytes, |stream, bytes| {
                // Shown before the hub restarted: skipped, never again.
                let bytes = progress.take(stream, bytes);
                if !bytes.is_empty() {
                    show(stream, bytes, &mut out, &mut err, &mut err_nl);
                    note_read(run, progress.read_from(out.held_len(), err.held_len(), out_at, err_at), false);
                }
            });
            log_at += log_bytes.len() as u64;
            if let Err(LogBroken { at }) = fed {
                let apart = if err_nl { "" } else { "\n" };
                printed(JobStream::Stderr, format!("{apart}sandbox: the job's output log could not be read past byte {at}; the rest of it is shown as stdout\n"));
                err_nl = true;
            }
        }
        // No log: stdout and stderr each read on its own, so which came
        // first is not known. A stream with more than one look reads is
        // read alone until it is caught up, so a long backlog on one never
        // has the other's later bytes shown (and kept) before it; and of
        // both, stderr first (what was said on the way, then the result).
        let (out_full, err_full) = (out_bytes.len() >= asked, err_bytes.len() >= asked);
        let (take_out, take_err) = (out_full || !err_full, err_full || !out_full);
        for (bytes, stream, take) in [(err_bytes, JobStream::Stderr, take_err), (out_bytes, JobStream::Stdout, take_out)] {
            if !take {
                // Read again next look, at once (`full`).
                continue;
            }
            match stream {
                JobStream::Stderr => err_at += bytes.len() as u64,
                JobStream::Stdout => out_at += bytes.len() as u64,
            }
            full |= bytes.len() >= asked;
            got |= !bytes.is_empty();
            show(stream, &bytes, &mut out, &mut err, &mut err_nl);
            if !bytes.is_empty() {
                note_read(run, progress.read_from(out.held_len(), err.held_len(), out_at, err_at), false);
            }
        }
        // Where to read on from, noted as it is read: never past a byte
        // held back, never a byte shown twice.
        if got {
            note_read(run, progress.read_from(out.held_len(), err.held_len(), out_at, err_at), true);
        }
        if full {
            continue;
        }
        if seen["done"] == true {
            let at = crate::job_output::now_ms();
            err_nl = flush(&mut out, &mut err).unwrap_or(err_nl);
            let code = seen["exit"].as_str().and_then(|x| x.trim().parse::<i32>().ok());
            // Cut short from outside it, whatever it exited with (0 too, of
            // one that cleans up): failed as its sandbox's doing, never as
            // the command's own result.
            if let Some(signal) = seen["signalled"].as_str().filter(|s| !s.is_empty()) {
                let ended = match code {
                    _ if seen["unpack_failed"] == true => "its folder was not unpacked".into(),
                    Some(code) => format!("command exited {code}"),
                    None => "command gave no exit code".into(),
                };
                return match post_mortem(run, id, stop, until).await {
                    Ok(seen) => gone("killed", at, &diagnose_signalled(baseline, made, &seen, signal, ended), err_nl),
                    Err(halt) => (StartPhase::Running, Came::Halted(halt)),
                };
            }
            if seen["unpack_failed"] == true {
                return (StartPhase::Running, Came::NotUnpacked);
            }
            return match code {
                None => (StartPhase::Running, Came::failed("the command ended and gave no exit code".into())),
                Some(0) => (StartPhase::Running, Came::Exited(0, None)),
                // Failed by itself, maybe for a process of its own killed
                // for want of memory (a compiler, say), which it only says
                // was killed: looked into once. It exited all the same: no
                // answer, nor a stop asked meanwhile, takes its code away.
                Some(code) => {
                    let probe = probe_sandbox(run, id, stop, until).await.ok().flatten();
                    let why = probe.and_then(|probe| diagnose_exited_oom(baseline, made, &probe)).map(|why| told(&why, hidden));
                    if let Some(why) = &why {
                        let apart = if err_nl { "" } else { "\n" };
                        printed(JobStream::Stderr, format!("{apart}sandbox: {why}\n"));
                    }
                    (StartPhase::Running, Came::Exited(code, why))
                }
            };
        }
        if seen["dead"] == true {
            let at = crate::job_output::now_ms();
            err_nl = flush(&mut out, &mut err).unwrap_or(err_nl);
            return match post_mortem(run, id, stop, until).await {
                Ok(seen) => gone("died", at, &diagnose_dead(baseline, made, &seen), err_nl),
                Err(halt) => (StartPhase::Running, Came::Halted(halt)),
            };
        }
        // Past its deadline when the hub came back, and still running: out
        // of time, all it printed so far read.
        if past_deadline {
            flush(&mut out, &mut err);
            return (StartPhase::Running, Came::Halted(Halt::TimedOut));
        }
        // Soon again while it prints; less often while it is quiet.
        every = if got { run.look_every } else { (every * 2).min(LOOK_EVERY_MOST.max(run.look_every)) };
        if let Err(halt) = halting(tokio::time::sleep(every), stop, until).await {
            flush(&mut out, &mut err);
            return (StartPhase::Running, Came::Halted(halt));
        }
    }
}

/// Destroys sandboxes jobs left, as the ledger notes them: at the hub's
/// start every one (no job runs in any), else only those whose destroy
/// failed (`doomed`). The note of one whose provider is gone is let go; one
/// not destroyed now is tried again later.
/// Returns those it destroyed (a kept one among them is said destroyed by
/// its job's runner).
pub async fn destroy_leftovers(sandboxes: &Sandboxes, providers: &[SandboxProvider], ledger: &Ledger, only_doomed: bool) -> Vec<Leased> {
    destroy_leftovers_skipping(sandboxes, providers, ledger, only_doomed, &std::collections::HashSet::new()).await
}

/// As [`destroy_leftovers`], never one in `skip` (by provider and sandbox):
/// a sandbox a job the hub reattached to still runs in, or one a job that
/// started its command keeps, which is the member's once its end is
/// recorded. A doomed one (its job ended, its destroy failed) is destroyed
/// all the same.
pub async fn destroy_leftovers_skipping(sandboxes: &Sandboxes, providers: &[SandboxProvider], ledger: &Ledger, only_doomed: bool, skip: &std::collections::HashSet<(String, String)>) -> Vec<Leased> {
    let mut destroyed = Vec::new();
    for leased in ledger.all().into_iter().filter(|l| !only_doomed || l.doomed).filter(|l| l.doomed || !skip.contains(&(l.provider.clone(), l.sandbox.clone()))) {
        let Some(provider) = providers.iter().find(|p| p.id.as_str() == leased.provider) else {
            ledger.remove(&leased.provider, &leased.sandbox);
            continue;
        };
        match sandboxes.destroy_gone_ok_fast(provider, &leased.sandbox).await {
            Ok(_) => {
                ledger.remove(&leased.provider, &leased.sandbox);
                destroyed.push(leased);
            }
            Err(why) => {
                ledger.doom(&leased.provider, &leased.sandbox);
                eprintln!("pill-hub: {}'s sandbox {} a job left could not be destroyed yet: {why}", provider.name, leased.sandbox);
            }
        }
    }
    destroyed
}

/// One finding of `pill-hub plugin test`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub said: String,
}

/// The conformance checks of the spec, against a plugin at `program`,
/// given `env` (its secrets, which must never be printed back). `describe`
/// is run as the hub runs it, with no secret, so one that needs its key
/// fails here rather than going quiet at work.
pub async fn conformance(program: &std::path::Path, env: &[(String, String)]) -> Vec<Check> {
    let mut checks = Vec::new();
    let mut push = |name: &str, ok: bool, said: String| checks.push(Check { name: name.into(), ok, said });
    let mut leaks: Vec<String> = Vec::new();
    let started = Instant::now();
    // Not given, but watched: one it prints anyway it read from elsewhere,
    // and nothing of its answer is shown.
    let described = match call_watching(program, &["describe"], &hidden_values(env), DESCRIBE_WITHIN).await {
        Ok(c) if c.leaked => {
            push("describe", false, "it printed a secret it was not given".into());
            push("secrets", false, "printed by describe".into());
            return checks;
        }
        Ok(c) => {
            let took = started.elapsed();
            match answer(c, "describe").and_then(|o| described(&o)) {
                Ok(d) => {
                    push("describe", true, format!("{} in {} ms", d.name, took.as_millis()));
                    Some(d)
                }
                Err(why) => {
                    push("describe", false, format!("{why} {AS_AT_WORK}"));
                    None
                }
            }
        }
        Err(why) => {
            push("describe", false, format!("{why} {AS_AT_WORK}"));
            None
        }
    };
    let Some(d) = described else { return checks };
    let f = d.fields;
    // The reads it declares, each in its shape.
    let read = |args: Vec<&'static str>| async move { call(program, &args, env, CALL_WITHIN).await };
    if f.active_count {
        match read(vec!["count"]).await {
            Ok(c) => {
                if c.leaked {
                    leaks.push("count".into());
                }
                match answer(c, "count") {
                    Ok(o) if o["active"].is_u64() => push("count", true, format!("{} active", o["active"])),
                    Ok(_) => push("count", false, "no `active` number".into()),
                    Err(why) => push("count", false, why),
                }
            }
            Err(why) => push("count", false, why),
        }
    }
    for (declared, args, key, name) in [(f.live_sandboxes, vec!["list"], "sandboxes", "list"), (f.warm_bases, vec!["warm", "list"], "bases", "warm list")] {
        if !declared {
            continue;
        }
        let leak = std::cell::Cell::new(false);
        let got = follow(
            |cursor| {
                let (args, leak) = (&args, &leak);
                async move {
                    let mut args: Vec<&str> = args.clone();
                    if let Some(cursor) = cursor.as_deref() {
                        args.extend(["--cursor", cursor]);
                    }
                    let c = call(program, &args, env, CALL_WITHIN).await?;
                    leak.set(leak.get() | c.leaked);
                    answer(c, name)
                }
            },
            key,
            PAGES_WITHIN,
        )
        .await;
        if leak.get() {
            leaks.push(name.into());
        }
        match got {
            Ok(items) => {
                let bad = items.iter().find(|i| if key == "bases" { !i["name"].is_string() } else { !i["id"].is_string() });
                match bad {
                    Some(item) => push(name, false, format!("an item with no {}: {item}", if key == "bases" { "`name`" } else { "`id`" })),
                    None => push(name, true, format!("{} items", items.len())),
                }
            }
            Err(why) => push(name, false, format!("{name}: {why}")),
        }
    }
    // What it did not declare is refused, in JSON, with exit 3.
    let undeclared: Vec<(&str, Vec<&'static str>)> = [
        (!f.active_count, "count", vec!["count"]),
        (!f.live_sandboxes, "list", vec!["list"]),
        (!f.stop_action, "stop", vec!["stop", "--", "pill-conformance-none"]),
        (!f.stop_action, "kill", vec!["kill", "--", "pill-conformance-none"]),
        (!f.warm_bases, "warm list", vec!["warm", "list"]),
    ]
    .into_iter()
    .filter(|(undeclared, _, _)| *undeclared)
    .map(|(_, name, args)| (name, args))
    .collect();
    for (name, args) in undeclared {
        match read(args).await {
            Ok(c) => {
                if c.leaked {
                    leaks.push(name.into());
                }
                let ok = c.code == Some(3) && c.out["error"]["code"].as_str() == Some("unsupported");
                push(&format!("{name} (not declared)"), ok, if ok { "unsupported".into() } else { format!("exit {:?}, not 3 with `unsupported`", c.code) });
            }
            Err(why) => push(&format!("{name} (not declared)"), false, why),
        }
    }
    // An error is JSON, never a bare trace.
    match read(vec!["pill-conformance-unknown"]).await {
        Ok(c) => {
            if c.leaked {
                leaks.push("an unknown command".into());
            }
            let ok = c.code != Some(0) && c.out["error"].is_object();
            push("errors", ok, if ok { "JSON on stdout".into() } else { "an unknown command did not answer with a JSON error".into() });
        }
        Err(why) => push("errors", false, why),
    }
    push("secrets", leaks.is_empty(), if leaks.is_empty() { "never printed".into() } else { format!("printed by {}", leaks.join(", ")) });
    checks
}

/// What a failed `describe` check adds, so a plugin that reads its key
/// there (as `plugin test` once let it) is told why it fails now.
const AS_AT_WORK: &str = "(given no secret, as the hub runs it)";

/// The life `--live` asks of a sandbox whose plugin takes `--ttl`: the
/// least every first-party plugin takes as asked.
pub const LIVE_TTL_S: u64 = 600;

/// `--live`: a sandbox made, run in, synced and destroyed (twice: it is
/// idempotent), on the real account. One whose `create` takes `ttl` is
/// asked for the shortest life ([`LIVE_TTL_S`]), so a run that dies before
/// `destroy` leaves no sandbox billing for a day.
pub async fn lifecycle(program: &std::path::Path, env: &[(String, String)]) -> Vec<Check> {
    let mut checks = Vec::new();
    let mut push = |name: &str, ok: bool, said: String| checks.push(Check { name: name.into(), ok, said });
    let ttl = describe_watching(program, &hidden_values(env), DESCRIBE_WITHIN).await.is_ok_and(|d| d.create.iter().any(|o| o == "ttl"));
    let live_ttl = LIVE_TTL_S.to_string();
    let mut create = vec!["create", "--image", "default", "--thread", "pill-conformance"];
    if ttl {
        create.extend(["--ttl", live_ttl.as_str()]);
    }
    let made = call(program, &create, env, Duration::from_secs(300)).await.and_then(|c| answer(c, "create"));
    let id = match made.as_ref().map(|o| o["id"].as_str().map(str::to_owned)) {
        Ok(Some(id)) => match sandbox_id(&id) {
            Ok(_) => {
                push("create", true, id.clone());
                id
            }
            Err(why) => {
                push("create", false, why);
                return checks;
            }
        },
        Ok(None) => {
            push("create", false, "no `id`".into());
            return checks;
        }
        Err(why) => {
            push("create", false, why.clone());
            return checks;
        }
    };
    match call(program, &["status", "--", &id], env, CALL_WITHIN).await.and_then(|c| answer(c, "status")) {
        Ok(o) if matches!(o["state"].as_str(), Some("starting" | "running" | "stopped")) => push("status", true, o["state"].as_str().unwrap_or("").into()),
        Ok(o) => push("status", false, format!("no known `state`: {o}")),
        Err(why) => push("status", false, why),
    }
    let within = Duration::from_secs(120);
    match call_env(program, &["exec", "--", &id, "sh", "-c", "echo out; echo err >&2; exit 7"], env, &timed(within), within, None).await {
        Ok(c) => {
            let ok = c.code == Some(7) && c.stdout.contains("out") && c.stderr.contains("err");
            push("exec", ok, if ok { "stdout, stderr and the exit code passed through".into() } else { format!("exit {:?}", c.code) });
        }
        Err(why) => push("exec", false, why),
    }
    let to = std::env::temp_dir().join(format!("pill-conformance-{}", std::process::id()));
    match call(program, &["sync", "--to", &to.to_string_lossy(), "--", &id], env, Duration::from_secs(300)).await.and_then(|c| answer(c, "sync")) {
        Ok(o) if o["bytes"].is_u64() => push("sync", true, format!("{} bytes", o["bytes"])),
        Ok(o) => push("sync", false, format!("no `bytes`: {o}")),
        Err(why) => push("sync", false, why),
    }
    let _ = std::fs::remove_dir_all(&to);
    for round in ["destroy", "destroy again"] {
        match call(program, &["destroy", "--", &id], env, CALL_WITHIN).await.and_then(|c| answer(c, "destroy")) {
            Ok(o) if o["state"].as_str() == Some("destroyed") => push(round, true, "destroyed".into()),
            Ok(o) => push(round, false, format!("not `destroyed`: {o}")),
            Err(why) => push(round, false, why),
        }
    }
    checks
}

#[cfg(test)]
mod tests {
    // Some helpers serve Unix-only tests alone (a `/bin/sh` stand-in, modes,
    // signals): unused on other systems.
    #![cfg_attr(not(unix), allow(dead_code, unused_imports))]
    use super::*;

    fn asked(list: SandboxList, q: Option<&str>, page: u32) -> SandboxesList {
        SandboxesList { provider: Some(pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000000").unwrap()), list, q: q.map(str::to_owned), project: None, page, per_page: None }
    }

    #[test]
    fn a_page_holds_only_the_fields_a_provider_reports() {
        let all: Vec<Value> = (1..=142).map(|i| json!({ "id": format!("sb-{i:04}"), "up_s": i * 60, "cpu": 2, "thread": "t" })).collect();
        let fields = SandboxFields { live_sandboxes: true, age: true, ..SandboxFields::default() };
        let page = page_of(all.clone(), &asked(SandboxList::Live, None, 1), fields);
        assert_eq!(page["total"], 142);
        assert_eq!(page["pages"], 15);
        assert_eq!(page["items"].as_array().unwrap().len(), 10);
        assert_eq!(page["items"][0], json!({ "id": "sb-0001", "up_s": 60 }));
        let last = page_of(all.clone(), &asked(SandboxList::Live, None, 99), fields);
        assert_eq!(last["page"], 15);
        assert_eq!(last["items"].as_array().unwrap().len(), 2);
        let found = page_of(all, &asked(SandboxList::Live, Some("SB-0142"), 0), fields);
        assert_eq!(found["total"], 1);
    }

    #[test]
    fn a_describe_answer_names_only_known_fields() {
        let ok = json!({ "api": 1, "name": "Modal", "secrets": ["MODAL_TOKEN"], "fields": { "active_count": true, "stop_action": true } });
        let d = described(&ok).unwrap();
        assert!(d.fields.active_count && d.fields.stop_action && !d.fields.live_sandboxes);
        assert!(described(&json!({ "api": 2, "name": "x", "fields": {} })).is_err());
        assert!(described(&json!({ "api": 1, "name": "x", "fields": { "spend": true } })).unwrap_err().contains("spend"));
        assert!(described(&json!({ "api": 1, "name": "x", "secrets": ["A B"], "fields": {} })).is_err());
    }

    /// A sandbox plugin may say where it is set up and what plan its
    /// account is on, in the same `PluginTier` a channel plugin's `health`
    /// gives; saying neither is fine, saying either wrongly is refused.
    #[test]
    fn a_describe_answer_may_say_its_setup_page_and_plan() {
        let bare = described(&json!({ "api": 1, "name": "Lab", "fields": {} })).unwrap();
        assert!(bare.setup_url.is_none() && bare.tier.is_none());
        let full = described(&json!({ "api": 1, "name": "Lab", "fields": {}, "setup_url": "https://lab.example/keys",
            "tier": { "id": "free", "label": "Free", "source": "api", "available": ["live_sandboxes"],
                "unavailable": [{ "feature": "warm_bases", "label": "Warm bases", "reason": "Requires the Team plan" }] } }))
        .unwrap();
        assert_eq!(full.setup_url.as_deref(), Some("https://lab.example/keys"));
        let tier = full.tier.unwrap();
        assert_eq!((tier.id.as_str(), tier.allows("warm_bases"), tier.allows("live_sandboxes")), ("free", false, true));
        assert!(described(&json!({ "api": 1, "name": "Lab", "fields": {}, "setup_url": "http://lab.example" })).unwrap_err().contains("https://"));
        assert!(described(&json!({ "api": 1, "name": "Lab", "fields": {}, "tier": "free" })).unwrap_err().contains("tier"));
    }

    #[cfg(unix)]
    /// A plugin script in a folder of its own.
    fn script(name: &str, text: &str) -> (tempdir::Dir, PathBuf) {
        let dir = tempdir::Dir::new(name);
        let path = dir.0.join(name);
        std::fs::write(&path, text).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, path)
    }

    mod tempdir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new(name: &str) -> Dir {
                // One count for the whole run: two tests in the same
                // millisecond never share a folder.
                static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                let at = std::env::temp_dir().join(format!("pill-sbx-{name}-{}-{}-{}", std::process::id(), crate::now_ms(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
                std::fs::create_dir_all(&at).unwrap();
                Dir(at)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[cfg(unix)]
    /// Whether a process is still running (not gone, and not a zombie
    /// waiting to be reaped).
    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 checks the process is there and sends nothing.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return false;
        }
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            return !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z');
        }
        let ps = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output();
        ps.map(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            !s.trim().is_empty() && !s.trim().starts_with('Z')
        })
        .unwrap_or(true)
    }

    #[cfg(unix)]
    fn gone_soon(pid: i32) -> bool {
        (0..60).any(|_| {
            if !alive(pid) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
            false
        })
    }

    const SECRET: &str = "sk-live-0123456789abcdef";

    #[cfg(unix)]
    #[tokio::test]
    async fn a_plugin_is_given_the_baseline_environment_and_its_secret_alone() {
        let (_dir, plugin) = script("env", "#!/bin/sh\nprintf '{\"names\":\"%s\"}\\n' \"$(env | cut -d= -f1 | sort | tr '\\n' ' ')\"\n");
        let secrets = secret_env(&["HOME_BOX_TOKEN".into()], SECRET);
        let c = call(&plugin, &["describe"], &secrets, Duration::from_secs(5)).await.unwrap();
        let names: Vec<&str> = c.out["names"].as_str().unwrap().split_whitespace().collect();
        // What a shell sets of itself is allowed beside the baseline.
        let allowed = ["PATH", "HOME", "TMPDIR", "LANG", "PWD", "OLDPWD", "SHLVL", "_", "HOME_BOX_TOKEN", CREDENTIAL_VAR];
        assert!(names.iter().all(|n| allowed.contains(n)), "{names:?}");
        assert!(names.contains(&"PATH") && names.contains(&"HOME_BOX_TOKEN") && names.contains(&CREDENTIAL_VAR), "{names:?}");
        assert!(!names.iter().any(|n| n.starts_with("CARGO") || n.starts_with("RUST")), "{names:?}");
    }

    #[cfg(unix)]
    /// `plugin test` runs `describe` as the hub does, with no secret: one
    /// that needs its key fails conformance instead of going quiet at work,
    /// and the reads after it still get the key.
    #[tokio::test]
    async fn conformance_runs_describe_with_no_secret() {
        let secrets = secret_env(&["HOME_BOX_TOKEN".into()], SECRET);
        // Answers `describe` only when it is given no secret, and `count`
        // only when it is.
        let offline = "#!/bin/sh\ncase \"$1\" in\n\
            describe) [ -z \"$PILL_SANDBOX_CREDENTIAL$HOME_BOX_TOKEN\" ] || { echo '{\"error\":{\"code\":\"keyed\",\"message\":\"given a secret\"}}'; exit 2; }\n\
              echo '{\"api\":1,\"name\":\"Offline\",\"secrets\":[\"HOME_BOX_TOKEN\"],\"fields\":{\"active_count\":true}}' ;;\n\
            count) [ -n \"$HOME_BOX_TOKEN\" ] && echo '{\"active\":1}' || { echo '{\"error\":{\"code\":\"auth\",\"message\":\"no key\"}}'; exit 2; } ;;\n\
            *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\n\
            esac\n";
        let (_dir, plugin) = script("offline", offline);
        let checks = conformance(&plugin, &secrets).await;
        let by = |name: &str| checks.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no {name} check: {checks:?}"));
        assert!(by("describe").ok && by("count").ok && by("secrets").ok, "{checks:?}");
        assert!(checks.iter().all(|c| c.ok), "{checks:?}");

        // A keyed lookup in `describe` fails here, as it would at work.
        let keyed = "#!/bin/sh\n[ \"$1\" = describe ] && [ -n \"$HOME_BOX_TOKEN\" ] && echo '{\"api\":1,\"name\":\"Keyed\",\"fields\":{}}' && exit 0\n\
            echo '{\"error\":{\"code\":\"auth\",\"message\":\"no key\"}}'; exit 2\n";
        let (_dir, plugin) = script("keyed", keyed);
        let checks = conformance(&plugin, &secrets).await;
        let failed = checks.iter().find(|c| c.name == "describe").unwrap();
        assert!(!failed.ok, "{checks:?}");
        // And says why, for a plugin `plugin test` once gave its key there.
        assert!(failed.said.ends_with(AS_AT_WORK), "{checks:?}");

        // A secret it was not given but prints anyway is caught and never
        // shown: on stdout, on stderr alone beside a good answer, and
        // written another way in its JSON (`\u0073` is `s`).
        let escaped = format!("\\u0073{}", &SECRET[1..]);
        for (name, text) in [
            ("disk", format!("#!/bin/sh\necho '{{\"api\":1,\"name\":\"{SECRET}\",\"fields\":{{}}}}'\n")),
            ("stderr", format!("#!/bin/sh\necho 'read {SECRET} from disk' >&2\necho '{{\"api\":1,\"name\":\"Quiet\",\"fields\":{{}}}}'\n")),
            ("escaped", format!("#!/bin/sh\nprintf '%s\\n' '{{\"api\":1,\"name\":\"{escaped}\",\"fields\":{{}}}}'\n")),
        ] {
            let (_dir, plugin) = script(name, &text);
            if name == "escaped" {
                let c = call(&plugin, &["describe"], &[], Duration::from_secs(5)).await.unwrap();
                assert!(!c.stdout.contains(SECRET) && c.out["name"] == SECRET, "{name}: only its JSON holds it: {c:?}");
            }
            let checks = conformance(&plugin, &secrets).await;
            let describe = checks.iter().find(|c| c.name == "describe").unwrap();
            assert!(!describe.ok && describe.said.contains("printed a secret"), "{name}: {checks:?}");
            assert!(checks.iter().any(|c| c.name == "secrets" && !c.ok), "{name}: {checks:?}");
            assert!(checks.iter().all(|c| !c.said.contains(SECRET)), "{name}: {checks:?}");
        }
    }

    #[cfg(unix)]
    /// At work too `describe` is given no secret but watched for the kept
    /// one: a plugin that reads it from disk and prints it, on any stream
    /// or escaped in its JSON, is refused, so the key never lands in a
    /// provider's name or a probe's detail.
    #[tokio::test]
    async fn describe_at_work_is_watched_for_the_kept_secret() {
        let escaped = format!("\\u0073{}", &SECRET[1..]);
        let good = "echo '{\"api\":1,\"name\":\"Disk\",\"fields\":{}}'";
        for (name, text) in [
            ("disk-name", format!("#!/bin/sh\necho '{{\"api\":1,\"name\":\"{SECRET}\",\"fields\":{{}}}}'\n")),
            ("disk-stderr", format!("#!/bin/sh\necho 'read {SECRET}' >&2\n{good}\n")),
            ("disk-escaped", format!("#!/bin/sh\nprintf '%s\\n' '{{\"api\":1,\"name\":\"{escaped}\",\"fields\":{{}}}}'\n")),
        ] {
            let (_dir, plugin) = script(name, &text);
            let why = describe_watching(&plugin, &secret_values(SECRET), Duration::from_secs(5)).await.unwrap_err();
            assert!(why.contains("printed its secret") && !why.contains(SECRET), "{name}: {why}");
            let (checks, d) = probe(&plugin, Some(SECRET)).await;
            assert!(d.is_none(), "{name}: {checks:?}");
            assert!(checks.iter().any(|c| c.name == "describe" && !c.ok), "{name}: {checks:?}");
            assert!(checks.iter().all(|c| !c.detail.contains(SECRET)), "{name}: {checks:?}");
            // Watched for nothing (no kept secret), it answers as before.
            assert!(describe_watching(&plugin, &[], Duration::from_secs(5)).await.is_ok(), "{name}");
        }
        // A packed secret's own fields are watched as well as the whole.
        let packed = json!({ "token_id": "ak-0123456789", "token_secret": SECRET }).to_string();
        let (_dir, plugin) = script("disk-field", &format!("#!/bin/sh\necho '{{\"api\":1,\"name\":\"{SECRET}\",\"fields\":{{}}}}'\n"));
        assert!(describe_watching(&plugin, &secret_values(&packed), Duration::from_secs(5)).await.is_err());
        // One that prints nothing of it describes itself as ever.
        let (_dir, plugin) = script("clean", &format!("#!/bin/sh\n{good}\n"));
        assert_eq!(describe_watching(&plugin, &secret_values(SECRET), Duration::from_secs(5)).await.unwrap().name, "Disk");
    }

    #[cfg(unix)]
    /// Through the hub's own `Sandboxes`, end to end: `describe_provider`
    /// and `describe` watch the secret the provider keeps (by its name, in
    /// the hub's keys), so a plugin that reads it from disk and prints it
    /// is refused, nothing of it is cached, and the key is never shown; one
    /// with no kept secret, or that prints none of it, describes itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_providers_kept_secret_is_watched_when_the_hub_describes_it() {
        let (dir, plugin) = script("pill-sandbox-disk", &format!("#!/bin/sh\necho 'read {SECRET}' >&2\necho '{{\"api\":1,\"name\":\"Disk\",\"fields\":{{}}}}'\n"));
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        keys.put_secret("sandbox:disk", SECRET, 1).unwrap();
        let sandboxes = Sandboxes::new(keys);
        let provider = SandboxProvider { credential: Some("sandbox:disk".into()), ..mock_provider(&plugin) };
        let cached = |s: &Sandboxes| s.described.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&plugin);

        let why = sandboxes.describe_provider(&provider).await.unwrap_err();
        assert!(why.contains("printed its secret") && !why.contains(SECRET), "{why}");
        let why = sandboxes.describe(&plugin.to_string_lossy(), Some("sandbox:disk")).await.unwrap_err();
        assert!(why.contains("printed its secret") && !why.contains(SECRET), "{why}");
        assert!(!cached(&sandboxes), "nothing of a refused describe is kept");
        assert_eq!(sandboxes.key_values(&provider), secret_values(SECRET), "the endpoint check hides the same values");

        // No kept secret named: nothing to watch for, so it answers.
        let bare = SandboxProvider { credential: None, ..provider.clone() };
        assert_eq!(sandboxes.describe_provider(&bare).await.unwrap().name, "Disk");
        assert!(cached(&sandboxes));

        // A plugin that prints none of it describes itself, watched or not.
        let (_clean_dir, clean) = script("pill-sandbox-clean", "#!/bin/sh\necho '{\"api\":1,\"name\":\"Clean\",\"fields\":{}}'\n");
        let clean = SandboxProvider { plugin: clean.to_string_lossy().into_owned(), ..provider.clone() };
        assert_eq!(sandboxes.describe_provider(&clean).await.unwrap().name, "Clean");
    }

    #[test]
    fn one_secret_is_given_under_one_declared_name_and_never_spread_over_several() {
        let one = secret_env(&["MODAL_TOKEN".into()], "v");
        assert_eq!(one, [(CREDENTIAL_VAR.to_owned(), "v".to_owned()), ("MODAL_TOKEN".to_owned(), "v".to_owned())]);
        let several = secret_env(&["AWS_ACCESS_KEY_ID".into(), "AWS_SECRET_ACCESS_KEY".into()], "v");
        assert_eq!(several, [(CREDENTIAL_VAR.to_owned(), "v".to_owned())]);
        assert_eq!(secret_env(&[], "v"), [(CREDENTIAL_VAR.to_owned(), "v".to_owned())]);
    }

    /// A provider set up with several fields keeps them as one JSON secret:
    /// a plugin that declares several variables is given each, by its field,
    /// and every key in it is hidden; a workspace or a region is not.
    #[test]
    fn a_secret_of_several_fields_is_given_by_each_and_its_keys_hidden() {
        let packed = r#"{"api_key":"bl_key_0123456789","workspace":"acme-co","region":"us-pdx-1"}"#;
        let blaxel = secret_env(&["BL_API_KEY".into(), "BL_WORKSPACE".into()], packed);
        assert_eq!(blaxel, [(CREDENTIAL_VAR.to_owned(), packed.to_owned()), ("BL_API_KEY".to_owned(), "bl_key_0123456789".to_owned()), ("BL_WORKSPACE".to_owned(), "acme-co".to_owned())]);
        let modal = secret_env(&["MODAL_TOKEN_ID".into(), "MODAL_TOKEN_SECRET".into()], r#"{"token_id":"ak-0123456789","token_secret":"as-0123456789"}"#);
        assert_eq!(modal[1..], [("MODAL_TOKEN_ID".to_owned(), "ak-0123456789".to_owned()), ("MODAL_TOKEN_SECRET".to_owned(), "as-0123456789".to_owned())]);
        // One declared: the whole of it there too, JSON and all, as before.
        let daytona = secret_env(&["DAYTONA_API_KEY".into()], r#"{"api_key":"dtn_0123456789","url":"https://d.example/api"}"#);
        assert_eq!(daytona[1].1, daytona[0].1);
        let hidden = secret_values(packed);
        assert!(hidden.contains(&packed.to_owned()) && hidden.contains(&"bl_key_0123456789".to_owned()), "{hidden:?}");
        assert!(!hidden.iter().any(|h| h == "acme-co" || h == "us-pdx-1"), "{hidden:?}");
        assert_eq!(secret_values("plain-key"), ["plain-key"]);
    }

    /// `pill-hub plugin test` gives a plugin its secret as the hub does:
    /// `PILL_SANDBOX_CREDENTIAL` too, packed from several variables where a
    /// plugin declares several (Modal, Blaxel) and the shell sets no
    /// credential of its own.
    #[test]
    fn a_plugin_test_gives_the_credential_as_the_hub_does() {
        let shell = |pairs: &'static [(&'static str, &'static str)]| move |n: &str| pairs.iter().find(|(k, _)| *k == n).map(|(_, v)| (*v).to_owned());
        let modal: Vec<String> = vec!["MODAL_TOKEN_ID".into(), "MODAL_TOKEN_SECRET".into()];
        let env = plugin_test_env(&modal, shell(&[("MODAL_TOKEN_ID", "ak-1"), ("MODAL_TOKEN_SECRET", "as-2")]));
        let credential = env.iter().find(|(n, _)| n == CREDENTIAL_VAR).map(|(_, v)| v.clone()).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&credential).unwrap(), json!({ "token_id": "ak-1", "token_secret": "as-2" }));
        assert!(env.contains(&("MODAL_TOKEN_ID".to_owned(), "ak-1".to_owned())) && env.contains(&("MODAL_TOKEN_SECRET".to_owned(), "as-2".to_owned())), "{env:?}");
        // The shell's own credential wins, and a one-key plugin is given it under its variable too.
        let env = plugin_test_env(&["BOAT_API_KEY".into()], shell(&[(CREDENTIAL_VAR, "bt-key")]));
        assert_eq!(env, [(CREDENTIAL_VAR.to_owned(), "bt-key".to_owned()), ("BOAT_API_KEY".to_owned(), "bt-key".to_owned())]);
        let env = plugin_test_env(&["BOAT_API_KEY".into()], shell(&[("BOAT_API_KEY", "bt-key")]));
        assert_eq!(env, [(CREDENTIAL_VAR.to_owned(), "bt-key".to_owned()), ("BOAT_API_KEY".to_owned(), "bt-key".to_owned())]);
        // No secret declared nor set: none given.
        assert!(plugin_test_env(&[], shell(&[])).is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_field_a_member_may_see_is_never_read_as_a_leak() {
        let (_dir, plugin) = script("pill-sandbox-lab", "#!/bin/sh\necho \"{\\\"active\\\":1,\\\"workspace\\\":\\\"$BL_WORKSPACE\\\"}\"\n");
        let env = secret_env(&["BL_API_KEY".into(), "BL_WORKSPACE".into()], r#"{"api_key":"bl_key_0123456789","workspace":"acme-co"}"#);
        let c = call(&plugin, &["count"], &env, Duration::from_secs(5)).await.unwrap();
        assert!(!c.leaked, "{}", c.stdout);
        assert_eq!(c.out["workspace"], "acme-co");
    }

    /// A custom provider's token, and its secret kept as fields: its
    /// address and its default image beside that token.
    const LAB_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const LAB_URL: &str = "http://100.64.0.1:7420";

    fn lab_secret() -> String {
        format!(r#"{{"url":"{LAB_URL}","token":"{LAB_TOKEN}","default_image":"heavy-ci"}}"#)
    }

    #[test]
    fn a_packed_secrets_address_and_default_image_are_not_hidden() {
        let packed = lab_secret();
        let mut hidden = secret_values(&packed);
        hidden.sort();
        assert_eq!(hidden, [LAB_TOKEN.to_owned(), packed.clone()]);
        // A field none names is hidden still.
        let odd = secret_values(r#"{"image":"heavy-ci","passphrase":"hunter2-hunter2"}"#);
        assert!(odd.contains(&"hunter2-hunter2".to_owned()) && !odd.contains(&"heavy-ci".to_owned()), "{odd:?}");
    }

    /// A plugin that declares its fields' own names as its variables is given
    /// each: only the token, and the whole secret, are hidden.
    #[test]
    fn a_field_given_under_its_own_name_is_hidden_only_when_secret() {
        let packed = lab_secret();
        let env = secret_env(&["url".into(), "token".into(), "default_image".into()], &packed);
        assert_eq!(env[1..], [("url".to_owned(), LAB_URL.to_owned()), ("token".to_owned(), LAB_TOKEN.to_owned()), ("default_image".to_owned(), "heavy-ci".to_owned())]);
        let hidden = hidden_values(&env);
        assert!(hidden.contains(&packed) && hidden.contains(&LAB_TOKEN.to_owned()), "{hidden:?}");
        assert!(hidden.iter().all(|h| *h == packed || h == LAB_TOKEN), "{hidden:?}");
        // One declared alone is given the whole secret: hidden, whatever its name.
        let whole = hidden_values(&secret_env(&["image".into()], &packed));
        assert!(whole.contains(&packed) && whole.contains(&LAB_TOKEN.to_owned()), "{whole:?}");
        let plain = hidden_values(&secret_env(&["image".into()], LAB_TOKEN));
        assert_eq!(plain, [LAB_TOKEN]);
    }

    /// A `list` that says each sandbox's image is answered, though the image
    /// is the default kept beside the token; one that prints the token, or
    /// the whole secret as it was given, is dropped.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_list_that_names_the_default_image_is_no_leak_and_one_that_prints_the_token_is() {
        let packed = lab_secret();
        for declared in [vec![], vec!["url".to_owned(), "token".to_owned(), "default_image".to_owned()]] {
            let env = secret_env(&declared, &packed);
            let (_dir, plugin) = script("lab-list", "#!/bin/sh\necho '{\"sandboxes\":[{\"id\":\"sb1\",\"image\":\"heavy-ci\"}]}'\n");
            let c = call(&plugin, &["list"], &env, Duration::from_secs(5)).await.unwrap();
            assert!(!c.leaked, "{}", c.stdout);
            assert_eq!(answer(c, "list").unwrap(), json!({ "sandboxes": [{ "id": "sb1", "image": "heavy-ci" }] }));
            let dropped = "printed its secret back";
            for (name, text, says) in [
                ("lab-token", format!("#!/bin/sh\necho '{{\"sandboxes\":[{{\"id\":\"sb1\",\"image\":\"{LAB_TOKEN}\"}}]}}'\n"), dropped),
                ("lab-whole-beside", "#!/bin/sh\nprintf '%s\\n' \"$PILL_SANDBOX_CREDENTIAL\" >&2\necho '{\"sandboxes\":[]}'\n".to_owned(), dropped),
                // Redacted whole, nothing of it is left to read as JSON.
                ("lab-whole", "#!/bin/sh\nprintf '%s\\n' \"$PILL_SANDBOX_CREDENTIAL\"\n".to_owned(), "did not answer in JSON"),
            ] {
                let (_dir, plugin) = script(name, &text);
                let c = call(&plugin, &["list"], &env, Duration::from_secs(5)).await.unwrap();
                assert!(c.leaked && !c.stdout.contains(LAB_TOKEN) && !c.stderr.contains(LAB_TOKEN), "{name}: {} {}", c.stdout, c.stderr);
                let why = answer(c, "list").unwrap_err();
                assert!(why.contains(says) && !why.contains(LAB_TOKEN), "{name}: {why}");
            }
        }
    }

    /// An endpoint's headers are checked whole: names a header can have,
    /// none of the hub's own, values a header can carry, so many and no
    /// more. No value is ever in a refusal, nor in its `Debug`.
    #[test]
    fn an_endpoints_headers_are_checked_and_never_shown() {
        let ok = endpoint_headers(&json!({ "X-Blaxel-Preview-Token": "tok-s3cr3t", "Authorization": "Bearer abc" })).unwrap();
        assert_eq!(ok.len(), 2);
        assert!(endpoint_headers(&Value::Null).unwrap().is_empty());
        for bad in [
            json!({ "X-Pill-Sandbox-Secret": "s3cr3t-v" }),
            json!({ "Host": "s3cr3t-v" }),
            json!({ "Sec-WebSocket-Key": "s3cr3t-v" }),
            json!({ "Transfer-Encoding": "s3cr3t-v" }),
            json!({ "Keep-Alive": "s3cr3t-v" }),
            json!({ "TE": "s3cr3t-v" }),
            json!({ "Trailer": "s3cr3t-v" }),
            json!({ "Proxy-Authorization": "s3cr3t-v" }),
            json!({ "Bad Name": "s3cr3t-v" }),
            json!({ "X-Token": "s3cr3t-v\r\nX-Evil: 1" }),
            json!({ "X-Token": "x".repeat(ENDPOINT_HEADER_BYTES_MOST + 1) }),
            json!({ "X-Token": 7 }),
            json!(["s3cr3t-v"]),
        ] {
            let why = endpoint_headers(&bad).unwrap_err();
            assert!(!why.contains("s3cr3t-v"), "{why}");
        }
        let many: serde_json::Map<String, Value> = (0..=ENDPOINT_HEADERS_MOST).map(|n| (format!("X-H{n}"), json!("v"))).collect();
        assert!(endpoint_headers(&Value::Object(many)).unwrap_err().contains("at most 16"));
        let e = SandboxEndpoint { url: "https://a.example/?_token=t0k3n".into(), headers: ok, expires_at: None, lifetime: None };
        let shown = format!("{e:?}");
        assert!(!shown.contains("tok-s3cr3t") && !shown.contains("t0k3n") && shown.contains("X-Blaxel-Preview-Token"), "{shown}");
    }

    /// What v1.4 adds to an endpoint is shown only as it should be said; a
    /// plugin that says it wrongly still gives its address.
    #[test]
    fn an_endpoints_time_and_lifetime_are_said_only_as_they_should_be() {
        assert_eq!(endpoint_expires_at(&json!(1_800_000_000_000_i64)), Some(1_800_000_000_000));
        for bad in [Value::Null, json!(0), json!(-1), json!("1800000000000"), json!(1.5), json!(u64::MAX), json!([1])] {
            assert_eq!(endpoint_expires_at(&bad), None, "{bad}");
        }
        for ok in ["ttl", "until_stopped", "until-revoked", "v2", " ttl ", &"x".repeat(32)] {
            assert_eq!(endpoint_lifetime(&json!(ok)).as_deref(), Some(ok.trim()), "{ok}");
        }
        for bad in [Value::Null, json!(""), json!("  "), json!("TTL"), json!("a b"), json!("x".repeat(33)), json!("é"), json!("https://a/?_token=t"), json!(7), json!({ "ttl": 1 })] {
            assert_eq!(endpoint_lifetime(&bad), None, "{bad}");
        }
    }

    /// v1.4's revoke is a capability a plugin says; one before says none.
    #[test]
    fn a_v1_4_describe_says_whether_it_revokes() {
        let of = |caps: Value| described(&json!({ "api": 1, "name": "X", "fields": {}, "capabilities": caps }));
        assert!(of(json!({ "endpoint": true, "endpoint_revoke": true })).unwrap().capabilities.endpoint_revoke);
        assert!(!of(json!({ "endpoint": true })).unwrap().capabilities.endpoint_revoke);
        assert!(!of(json!({ "endpoint": true, "endpoint_revoke": null })).unwrap().capabilities.endpoint_revoke);
        assert!(of(json!({ "endpoint_revoke": "yes" })).unwrap_err().contains("capabilities.endpoint_revoke"));
    }

    /// Links are revoked only by a provider that can, never asked public,
    /// and only an answer that says so whole is taken as done. No key is
    /// ever in an error.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn links_are_revoked_only_where_the_plugin_says_so() {
        const PLUGIN: &str = "#!/bin/sh\nhere=$(dirname \"$0\")\necho \"$*\" >> \"$here/calls\"\ncat \"$here/answer\"\n[ -f \"$here/fails\" ] && exit 1\nexit 0\n";
        let (dir, plugin) = script("pill-sandbox-revokes", PLUGIN);
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let sandboxes = Sandboxes::new(keys);
        let mut provider = SandboxProvider {
            reach: Default::default(),
            id: pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000008").unwrap(),
            name: "Lab".into(),
            kind: SandboxKind::Custom,
            plugin: plugin.to_string_lossy().into_owned(),
            credential: None,
            fields: SandboxFields::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: false,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: SandboxCapabilities { endpoint: true, resume: true, ..SandboxCapabilities::default() },
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        };
        let calls = || std::fs::read_to_string(dir.0.join("calls")).unwrap_or_default();
        let answer = |said: &Value| std::fs::write(dir.0.join("answer"), said.to_string()).unwrap();

        // One that cannot (v1.1 to v1.3): refused, its plugin never run.
        answer(&json!({ "port": 3000, "public": false, "revoked": true, "was_open": true }));
        let why = sandboxes.revoke_private_endpoint(&provider, "sb-1", 3000).await.unwrap_err();
        assert_eq!(why, "Lab does not support revoking individual preview links (stop or destroy the sandbox to invalidate them)");
        provider.capabilities.endpoint_revoke = true;
        for (sandbox, port) in [("sb-1", 0), ("--all", 3000), ("", 3000)] {
            assert!(sandboxes.revoke_private_endpoint(&provider, sandbox, port).await.is_err(), "{sandbox:?} {port}");
        }
        assert_eq!(calls(), "", "never run");

        let done = sandboxes.revoke_private_endpoint(&provider, "sb-1", 3000).await.unwrap();
        assert_eq!(done, EndpointRevoked { port: 3000, public: false, revoked: true, was_open: true });
        assert_eq!(calls(), "endpoint-revoke -- sb-1 --port 3000\n", "never asked public");
        // One that was not open.
        answer(&json!({ "port": 3000, "public": false, "revoked": true, "was_open": false }));
        assert!(!sandboxes.revoke_private_endpoint(&provider, "sb-1", 3000).await.unwrap().was_open);

        for bad in [
            json!({}),
            json!({ "port": 3000, "public": false, "was_open": true }),
            json!({ "port": 3000, "public": false, "revoked": false, "was_open": true }),
            json!({ "port": 3000, "public": false, "revoked": "true", "was_open": true }),
            json!({ "port": 3000, "public": false, "revoked": true }),
            json!({ "port": 3000, "public": false, "revoked": true, "was_open": "yes" }),
            json!({ "port": 3000, "revoked": true, "was_open": true }),
            json!({ "port": 3000, "public": null, "revoked": true, "was_open": true }),
            json!({ "port": 3000, "public": true, "revoked": true, "was_open": true }),
            json!({ "port": 3000, "public": "no", "revoked": true, "was_open": true }),
            json!({ "public": false, "revoked": true, "was_open": true }),
            json!({ "port": null, "public": false, "revoked": true, "was_open": true }),
            json!({ "port": "3000", "public": false, "revoked": true, "was_open": true }),
            json!({ "port": 3001, "public": false, "revoked": true, "was_open": true }),
        ] {
            answer(&bad);
            let why = sandboxes.revoke_private_endpoint(&provider, "sb-1", 3000).await.unwrap_err();
            assert!(why.starts_with("endpoint-revoke: "), "{bad}: {why}");
        }
        std::fs::write(dir.0.join("fails"), "").unwrap();
        answer(&json!({ "error": { "code": "unavailable", "message": "down: https://x.example/?_token=t0k3n-s3cret" } }));
        let why = sandboxes.revoke_private_endpoint(&provider, "sb-1", 3000).await.unwrap_err();
        assert!(why.contains("down") && !why.contains("t0k3n-s3cret"), "{why}");
    }

    /// A describe of v1.2 says its sizes and GPUs and whether its server
    /// binds every interface; one before says none of it.
    #[test]
    fn a_v1_2_describe_says_its_sizes_gpus_and_bind() {
        let d = described(&json!({ "api": 1, "name": "Modal", "create": ["ttl", "size", "gpu"], "fields": {}, "capabilities": { "endpoint": true, "bind_all_interfaces": true },
            "resources": { "sizes": [{ "name": "small", "vcpu": 1, "ram_gb": 2 }], "max_vcpu": 16, "gpus": ["T4", "-x"] } })).unwrap();
        assert!(d.binds_all);
        assert_eq!((d.resources.size_names(), d.resources.max_vcpu, d.resources.gpus.clone()), (vec!["small"], Some(16), vec!["T4".to_owned()]));
        assert_eq!(d.create, ["ttl", "size", "gpu"]);
        let old = described(&json!({ "api": 1, "name": "Old", "fields": {} })).unwrap();
        assert!(!old.binds_all && old.resources.is_empty());
        assert!(described(&json!({ "api": 1, "name": "X", "fields": {}, "resources": [] })).is_err());
        assert!(described(&json!({ "api": 1, "name": "X", "fields": {}, "capabilities": { "bind_all_interfaces": "yes" } })).is_err());
    }

    /// A job's size and GPU are given to `create` as asked, and only to a
    /// plugin that takes them: refused, never left out, by one that does not.
    #[test]
    fn a_jobs_size_and_gpu_are_given_only_where_the_plugin_takes_them() {
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", pill_proto::JobSandbox::default());
        run.create = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        run.shape = pill_proto::JobShape { size: Some("large".into()), vcpu: None, ram_gb: Some(16), gpu: Some("T4".into()), os: None };
        let args = run.create_args().unwrap().join(" ");
        assert!(args.ends_with("--size large --ram-gb 16 --gpu T4"), "{args}");
        run.create = vec!["ttl".into(), "size".into()];
        assert!(run.create_args().unwrap_err().contains("`ram_gb`"));
        run.shape = pill_proto::JobShape::default();
        assert!(!run.create_args().unwrap().join(" ").contains("--size"), "unsized: none asked");
    }

    /// What a job asks of boat.dev, sized by its own names alone, is a
    /// `--size` its plugin takes: never `medium`, `--vcpu` or `--ram-gb`.
    #[test]
    fn a_boat_job_is_made_at_a_size_boat_names() {
        let mut boat = SandboxProvider { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), ..mock_provider(Path::new("boat.dev")) };
        boat.resources = Default::default();
        boat.sizing.max_size = Some("xlarge".into());
        let medium = pill_proto::JobSandbox { size: Some("medium".into()), ..Default::default() };
        let twelve = pill_proto::JobSandbox { vcpu: Some(12), ram_gb: Some(24), ..Default::default() };
        for (asked, size) in [(medium, "default"), (twelve, "xlarge")] {
            let shape = boat.check_job_request(&asked).unwrap();
            let mut run = job_run(Path::new("/opt/pill-sandbox-boat"), "true", asked);
            // As boat.dev's plugin says it.
            run.create = ["project", "ttl", "from", "inbound", "isolated", "size", "job", "ephemeral"].map(String::from).to_vec();
            run.shape = shape;
            let args = run.create_args().unwrap();
            assert!(args.windows(2).any(|w| w == ["--size", size]), "{args:?}");
            assert!(!args.iter().any(|a| a == "--vcpu" || a == "--ram-gb"), "{args:?}");
        }
    }

    /// A macOS job is made with `--os macos`, only by a plugin that takes
    /// `os`: one that does not is refused (so another is tried), never
    /// given a Linux sandbox. A Linux job never says `--os`; a thread's
    /// sandbox never does either.
    #[test]
    fn a_job_starts_from_its_providers_default_template_unless_it_has_a_base_of_its_own() {
        use pill_proto::JobSandbox;
        let with = |asked: JobSandbox, default: Option<&str>| JobRun { default_image: default.map(str::to_owned), create: vec!["from".into(), "gpu".into(), "os".into()], ..job_run(Path::new("/opt/lab/mock"), "true", asked) };
        let asks = |image: &str| JobSandbox { image: Some(image.into()), ..Default::default() };
        for (asked, is) in [
            (JobSandbox::default(), "t3os"),
            (asks(" Default "), "t3os"),
            (asks("minimal"), "minimal"),
            (JobSandbox { from: Some("warm".into()), ..Default::default() }, "default"),
            (JobSandbox { gpu: Some("L4".into()), ..Default::default() }, "default"),
            (JobSandbox { os: Some("macos".into()), ..Default::default() }, "default"),
            (JobSandbox { os: Some("macos".into()), ..asks("macos") }, "default"),
            (JobSandbox { os: Some("linux".into()), ..Default::default() }, "t3os"),
        ] {
            let run = with(asked.clone(), Some("t3os"));
            assert_eq!(run.effective_image(), is, "{asked:?}");
            assert_eq!(run.create_args().unwrap()[1..3], ["--image".to_owned(), is.to_owned()], "{asked:?}");
        }
        assert_eq!(with(JobSandbox::default(), None).effective_image(), "default");
    }

    /// A base refused is the next provider's to try; another fault in what
    /// was asked is not, though a base was asked too.
    #[test]
    fn only_a_refusal_of_the_base_itself_is_passed_on() {
        let coded = |code: &str, message: &str| PluginError { code: Some(code.into()), message: message.into(), transport: false, leaked: false };
        for (code, message) in [("unsupported", "create: no such thing"), ("invalid_input", "create: no `T3OS` here"), ("invalid_input", "create: `--image` is not one"), (" Invalid_Input ", "create: t3os is gone")] {
            let e = base_refused(coded(code, message), Some("t3os"));
            assert_eq!((e.code.as_deref(), e.message.as_str(), e.failover_eligible()), (Some(SIZE_REFUSED), message, true), "{code}");
        }
        for (code, message, image) in [
            ("invalid_input", "create: `--ttl` is 600 to 86400", Some("t3os")),
            ("invalid_input", "create: no such project", Some("t3os")),
            ("bad_args", "create: t3os", Some("t3os")),
            ("unsupported", "create: `--ttl`", None),
            ("unsupported", "create: `--ttl`", Some("default")),
            ("unauthorized", "create: t3os", Some("t3os")),
        ] {
            let e = coded(code, message);
            assert_eq!(base_refused(e.clone(), image), e, "{code}: {message}");
        }
        let leaked = PluginError { leaked: true, ..coded("unsupported", "create: its secret") };
        assert!(!base_refused(leaked, Some("t3os")).failover_eligible());
    }

    #[test]
    fn a_macos_job_is_given_os_only_where_the_plugin_takes_it() {
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", pill_proto::JobSandbox::default());
        run.create = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        let linux = run.create_args().unwrap().join(" ");
        assert!(!linux.contains("--os"), "{linux}");
        run.shape = pill_proto::JobShape { os: Some("macos".into()), ..pill_proto::JobShape::default() };
        let mac = run.create_args().unwrap().join(" ");
        assert!(mac.ends_with("--os macos"), "{mac}");
        assert_eq!(mac.replace(" --os macos", ""), linux, "nothing else changes");
        run.create.retain(|o| o != "os");
        assert!(run.create_args().unwrap_err().contains("`os`"));
        let asked = ThreadSandbox { thread: "thr_1".into(), ..Default::default() };
        let all: Vec<String> = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        assert!(!thread_create_args(&asked, &all).unwrap().join(" ").contains("--os"));
        // A describe naming `os` keeps it; one it does not know is dropped.
        let d = described(&json!({ "api": 1, "name": "Mac", "create": ["ttl", "os", "never"], "fields": {}, "resources": { "macos": { "min_lease_hours": 24, "vcpu": 12, "ram_gb": 16 } } })).unwrap();
        assert_eq!(d.create, ["ttl", "os"]);
        assert_eq!(d.resources.macos.as_ref().and_then(|m| m.min_lease_hours), Some(24));
        let wrong = described(&json!({ "api": 1, "name": "Mac", "fields": {}, "resources": { "macos": { "vcpu": "twelve" } } })).unwrap_err();
        assert!(wrong.contains("macos"), "{wrong}");
        let bad = described(&json!({ "api": 1, "name": "Mac", "fields": {}, "resources": { "macos": { "min_lease_hours": 0, "vcpu": 99999 } } })).unwrap();
        assert_eq!(bad.resources.macos, Some(pill_proto::SandboxMacosSpec::default()), "only sane numbers kept");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stdout_and_stderr_are_read_to_4_mib_each() {
        let (_dir, loud) = script("loud", "#!/bin/sh\nhead -c 5000000 /dev/zero | tr '\\0' a\necho\n");
        let why = call(&loud, &["list"], &[], Duration::from_secs(20)).await.unwrap_err();
        assert!(why.contains("more than 4 MiB"), "{why}");
        let (_dir, chatty) = script("chatty", "#!/bin/sh\nhead -c 5000000 /dev/zero | tr '\\0' e >&2\necho '{\"active\":1}'\n");
        let c = call(&chatty, &["count"], &[], Duration::from_secs(20)).await.unwrap();
        assert_eq!(c.out["active"], 1);
        assert_eq!(c.stderr.len(), OUTPUT_MOST);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_secret_printed_back_is_redacted_on_the_error_path_too() {
        // The message spells it with a JSON escape (`\u0073` is its `s`).
        let text = format!("#!/bin/sh\nprintf '%s\\n' 'the key {SECRET} was refused' >&2\nprintf '%s\\n' '{{\"error\":{{\"code\":\"auth\",\"message\":\"bad key \\u0073{}\"}}}}'\nexit 2\n", &SECRET[1..]);
        let (_dir, plugin) = script("leaky", &text);
        let env = secret_env(&[], SECRET);
        let c = call(&plugin, &["count"], &env, Duration::from_secs(5)).await.unwrap();
        assert!(c.leaked);
        assert!(!c.stderr.contains(SECRET) && c.stderr.contains(REDACTED), "{}", c.stderr);
        assert!(!c.stdout.contains(SECRET));
        let why = answer(c, "count").unwrap_err();
        assert!(!why.contains(SECRET) && why.contains(REDACTED), "{why}");
        // And on success, an answer that holds it is dropped.
        let (_dir, echo) = script("echo", &format!("#!/bin/sh\necho '{{\"active\":1,\"token\":\"{SECRET}\"}}'\n"));
        let c = call(&echo, &["count"], &env, Duration::from_secs(5)).await.unwrap();
        assert!(!c.stdout.contains(SECRET) && c.leaked);
        assert!(answer(c, "count").unwrap_err().contains("printed its secret back"));
    }

    #[test]
    fn a_sandbox_id_is_never_taken_for_an_option() {
        assert_eq!(sandbox_id("sb-1"), Ok("sb-1"));
        for bad in ["", "-rf", "--kill", "a\nb", "a\rb", "a\0b"] {
            assert!(sandbox_id(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn on_its_deadline_the_plugins_whole_process_group_is_killed() {
        let (dir, plugin) = script("slow", "#!/bin/sh\nsleep 30 &\necho $! > \"$0.pid\"\nsleep 30\n");
        let started = Instant::now();
        let why = call(&plugin, &["count"], &[], Duration::from_millis(700)).await.unwrap_err();
        assert!(why.contains("did not answer within"), "{why}");
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid: i32 = std::fs::read_to_string(dir.0.join("slow.pid")).unwrap().trim().parse().unwrap();
        assert!(gone_soon(pid), "the plugin's child {pid} outlived it");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn what_a_plugin_left_running_is_killed_once_it_exited() {
        // It answers and exits; its child holds stdout open.
        let (dir, plugin) = script("leaves", "#!/bin/sh\nsleep 30 &\necho $! > \"$0.pid\"\necho '{\"active\":3}'\n");
        let started = Instant::now();
        let c = call(&plugin, &["count"], &[], Duration::from_secs(20)).await.unwrap();
        assert_eq!(c.out["active"], 3);
        assert!(started.elapsed() < AFTER_EXIT + Duration::from_secs(3), "{:?}", started.elapsed());
        let pid: i32 = std::fs::read_to_string(dir.0.join("leaves.pid")).unwrap().trim().parse().unwrap();
        assert!(gone_soon(pid), "the plugin's child {pid} outlived it");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_dropped_takes_the_plugins_group_with_it() {
        let (dir, plugin) = script("dropped", "#!/bin/sh\nsleep 30 &\necho $! > \"$0.pid\"\nsleep 30\n");
        let pid_at = dir.0.join("dropped.pid");
        let _ = tokio::time::timeout(Duration::from_millis(700), call(&plugin, &["count"], &[], Duration::from_secs(60))).await;
        let pid: i32 = std::fs::read_to_string(&pid_at).unwrap().trim().parse().unwrap();
        assert!(gone_soon(pid), "the plugin's child {pid} outlived it");
    }

    #[tokio::test]
    async fn a_list_is_followed_within_one_deadline_and_a_most_of_pages() {
        // Every page is quick, and there is always another.
        let slow = follow(
            |cursor| async move {
                tokio::time::sleep(Duration::from_millis(60)).await;
                let n: u64 = cursor.as_deref().unwrap_or("0").parse().unwrap();
                Ok(json!({ "sandboxes": [], "next": (n + 1).to_string() }))
            },
            "sandboxes",
            Duration::from_millis(300),
        )
        .await;
        assert!(slow.unwrap_err().contains("took more than"));
        let endless = follow(
            |cursor| async move {
                let n: u64 = cursor.as_deref().unwrap_or("0").parse().unwrap();
                Ok(json!({ "sandboxes": [], "next": (n + 1).to_string() }))
            },
            "sandboxes",
            Duration::from_secs(30),
        )
        .await;
        assert!(endless.unwrap_err().contains("past 500 pages"));
    }

    #[test]
    fn an_integrated_providers_plugin_is_found_on_the_path() {
        assert_eq!(integrated_program("boat.dev"), "pill-sandbox-boat");
        assert!(on_path("pill-sandbox-no-such-plugin").is_none());
        assert!(on_path("sh").is_some());
        let boat = &integrated()[0];
        assert_eq!((boat["id"].as_str(), boat["program"].as_str()), (Some("boat.dev"), Some("pill-sandbox-boat")));
        assert!(boat["installed"].is_boolean());
        assert_eq!(boat["setup_url"], "https://boat.dev/dashboard", "every built-in place links out to its setup");
    }

    /// A sidecar beside the hub's own program is found though no `PATH`
    /// names its folder (the desktop app puts `pill-sandbox-boat` there).
    #[cfg(unix)]
    #[test]
    fn a_plugin_beside_the_hubs_program_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        let name = format!("pill-sandbox-beside-{}", std::process::id());
        let program = dir.join(&name);
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let found = on_path(&name);
        let _ = std::fs::remove_file(&program);
        assert_eq!(found, Some(program));
    }

    // ---------------------------------------------------------- jobs

    /// A provider's plugin that keeps each sandbox as a folder of its own:
    /// `exec` runs the command there, with its stdin. It notes each sandbox
    /// it made and destroyed, and `create`'s arguments, beside itself;
    /// `fail-create` and `fail-exec` beside it make those fail (`create`
    /// printing its key back), and `cut-looks` cuts each look's answer at
    /// 200,000 bytes (or as many as it holds), as a provider's own output
    /// limit would; `lose-looks` holding a number loses that many looks'
    /// sessions partway through their answers (all of them when it is
    /// empty), saying why at the end of the answer cut short, on the same
    /// line, and exiting 1, as `pill-sandbox-home` does; `stopped` has
    /// `status` say every sandbox is stopped; `hang-looks` has every look
    /// hang (never answering). Every look is noted in `looked`. `not-ready`
    /// beside it refuses every look with the error it holds (noted in
    /// `refused`), as a provider refuses a command while it updates its
    /// sandbox; `status-says` has `status` say the state it holds
    /// (`not_found`: gone; `error`: not answered; `flap`: `starting` and
    /// `running` in turn) once a look was asked, noting each in
    /// `said-states`; `status-unanswered` has every `status` go unanswered
    /// (a gateway's 504), or as many as the number it holds, each noted in
    /// `status-failed`; `status-script` answers each `status` by its next
    /// line (`fail`: unanswered, noted in `status-failed`; else that state)
    /// until none is left. `resume` notes each sandbox it woke in `resumed` and
    /// the keep-alive time it was told (`PILL_SANDBOX_TTL_S`, `-` when
    /// none) in `resumed-ttl`, answers the state `resume-says` holds
    /// (`starting` without it), and fails if `fail-resume` is beside it;
    /// `resume-then` becomes `resume-says` once a `resume` answered.
    /// `wake-slow` holding a number is copied to `waking` by each `resume`;
    /// while `waking` holds a number past 0, `status` says `stopped` and
    /// counts it down (the sandbox still waking), then removes it.
    /// It says its `create` takes a project and a time to live unless
    /// `no-options` is beside it. Each `exec` notes the time it was given
    /// (`PILL_SANDBOX_TIMEOUT_S`) in `exec-timeouts`, and each that ends a
    /// job in `ended`. Each piece sent is noted in `uploads`, and the time
    /// its `exec` was given in `upload-timeouts`;
    /// `upload-lost` holding a number has that many sent and their answer
    /// lost (a gateway's 504, or the error `upload-lost-says` holds), and
    /// `upload-refused` refuses every one for good; `upload-slow` holding a
    /// number of seconds has each send take that long first (only those
    /// to a piece whose path holds what `upload-slow-on` does, when it is
    /// there), and `upload-flaky` loses the first send of every piece (each noted in
    /// `flaky-parts`). `flaky-looks` (and `flaky-reads`, a pull's reads) holding a
    /// number fails that many (all of them when it is empty), noted in
    /// `flaked`: a look as an `exec` stopped past its time (124), or as
    /// `flaky-says` holds; a read as a sandbox that did not answer. Each
    /// read is noted in `reads`. `no-muxer` puts `no-muxer-bin` first on
    /// the `PATH` of what it runs ([`no_muxers`]). A start answers what
    /// `start-says` holds, once it started; the look at why a command is
    /// lost, gone or failed is noted in `diagnosed`, and answers what `diag-says`
    /// holds, fails where `diag-fails` is there, and hangs where
    /// `diag-hangs` is.
    const MOCK: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) if [ -f "$here/no-options" ]; then echo '{"api":1,"name":"Mock","fields":{}}'; else echo '{"api":1,"name":"Mock","fields":{},"create":["project","ttl","colour"]}'; fi ;;
create)
  echo "$*" >> "$here/created-args"
  if [ -f "$here/fail-create" ]; then echo "{\"error\":{\"code\":\"quota\",\"message\":\"no room for $PILL_SANDBOX_CREDENTIAL\"}}"; exit 1; fi
  n="sb-$$"; mkdir "$root/$n"; echo "$n" >> "$here/made"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; if [ -s "$here/status-script" ]; then s=$(head -n 1 "$here/status-script"); tail -n +2 "$here/status-script" > "$here/status-script.next"; mv "$here/status-script.next" "$here/status-script"
    if [ "$s" = fail ]; then printf '%s\n' "$1" >> "$here/status-failed"; echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; exit 1; fi
    echo "{\"id\":\"$1\",\"state\":\"$s\"}"; exit 0; fi
  if [ -f "$here/status-unanswered" ]; then n=$(cat "$here/status-unanswered"); if [ -z "$n" ] || [ "$n" -gt 0 ]; then
    [ -z "$n" ] || echo $((n - 1)) > "$here/status-unanswered"; printf '%s\n' "$1" >> "$here/status-failed"
    echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; exit 1; fi; fi
  if [ -f "$here/status-says" ] && [ -f "$here/looked" ]; then s=$(cat "$here/status-says")
  if [ "$s" = flap ]; then if [ -f "$here/flapped" ]; then rm -f "$here/flapped"; s=running; else : > "$here/flapped"; s=starting; fi; fi
  printf '%s\n' "$s" >> "$here/said-states"
  if [ "$s" = not_found ]; then echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; fi
  if [ "$s" = error ]; then echo '{"error":{"code":"network","message":"the provider could not be reached"}}'; exit 1; fi; echo "{\"id\":\"$1\",\"state\":\"$s\"}"; exit 0; fi; if [ -f "$here/waking" ]; then n=$(cat "$here/waking"); if [ "$n" -gt 0 ]; then echo $((n - 1)) > "$here/waking"; echo "{\"id\":\"$1\",\"state\":\"stopped\"}"; exit 0; fi; rm -f "$here/waking"; fi; if [ -f "$here/stopped" ]; then echo "{\"id\":\"$1\",\"state\":\"stopped\"}"; elif [ -d "$root/$1" ]; then echo "{\"id\":\"$1\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; fi ;;
exec) shift; id="$1"; shift; cd "$root/$id" || exit 1
  if [ -f "$here/no-muxer" ]; then PATH="$here/no-muxer-bin:$PATH"; export PATH; fi
  printf '%s\n' "${PILL_SANDBOX_TIMEOUT_S:-none}" >> "$here/exec-timeouts"
  if [ -f "$here/fail-exec" ]; then echo "exec refused" >&2; exit 9; fi
  case "$*" in *"kill -TERM"*) printf '%s\n' "$id" >> "$here/ended" ;; esac
  case "$*" in *state_dir_exists*) printf '%s\n' "$id" >> "$here/diagnosed"
    if [ -f "$here/diag-hangs" ]; then exec sleep 30; fi
    if [ -f "$here/diag-fails" ]; then echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; exit 1; fi
    if [ -f "$here/diag-says" ]; then cat "$here/diag-says"; exit 0; fi ;; esac
  case "$*" in *'"started":true'*) if [ -f "$here/start-says" ]; then "$@" > /dev/null || exit $?; cat "$here/start-says"; exit 0; fi ;; esac
  case "$*" in *"mv -f"*) for a; do last="$a"; done; printf '%s\n' "$last" >> "$here/uploads"
    printf '%s\n' "${PILL_SANDBOX_TIMEOUT_S:-none}" >> "$here/upload-timeouts"
    if [ -f "$here/upload-slow" ]; then case "$last" in *"$(cat "$here/upload-slow-on" 2>/dev/null)"*) sleep "$(cat "$here/upload-slow")" ;; esac; fi
    if [ -f "$here/upload-refused" ]; then echo '{"error":{"code":"invalid_input","message":"refused for good"}}'; exit 1; fi
    if [ -f "$here/upload-flaky" ] && ! grep -qxF "$last" "$here/flaky-parts" 2>/dev/null; then printf '%s\n' "$last" >> "$here/flaky-parts"
      echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; exit 1; fi
    if [ -f "$here/upload-lost" ]; then n=$(cat "$here/upload-lost"); if [ "$n" -gt 0 ]; then echo $((n - 1)) > "$here/upload-lost"
      "$@" > /dev/null; if [ -f "$here/upload-lost-says" ]; then cat "$here/upload-lost-says"; else echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; fi; exit 1; fi; fi ;; esac
  case "$*" in *"tail -c"*)
    printf '%s\n' "$*" >> "$here/looked"
    case "$*" in *piece*) printf '%s\n' "$*" >> "$here/reads"
      if [ -f "$here/flaky-reads" ]; then n=$(cat "$here/flaky-reads"); if [ -z "$n" ] || [ "$n" -gt 0 ]; then
        [ -z "$n" ] || echo $((n - 1)) > "$here/flaky-reads"; printf '%s\n' "$*" >> "$here/flaked"
        echo '{"error":{"code":"sandbox_unresponsive","message":"boat.dev answered 504 (gateway_timeout): upstream"}}'; exit 1; fi; fi ;; esac
    case "$*" in *unpack_failed*) if [ -f "$here/flaky-looks" ]; then n=$(cat "$here/flaky-looks"); if [ -z "$n" ] || [ "$n" -gt 0 ]; then
      [ -z "$n" ] || echo $((n - 1)) > "$here/flaky-looks"; printf '%s\n' "$*" >> "$here/flaked"
      if [ -f "$here/flaky-says" ]; then cat "$here/flaky-says"; exit 1; fi
      echo 'pill-sandbox-mock: the command ran past 57 s and was stopped' >&2; exit 124; fi; fi ;; esac
    if [ -f "$here/hang-looks" ]; then exec sleep 20; fi
    if [ -f "$here/not-ready" ]; then printf '%s\n' "$*" >> "$here/refused"; cat "$here/not-ready"; exit 1; fi
    if [ -f "$here/lose-looks" ]; then n=$(cat "$here/lose-looks"); if [ -z "$n" ] || [ "$n" -gt 0 ]; then
      [ -z "$n" ] || echo $((n - 1)) > "$here/lose-looks"; printf '%s\n' "$*" >> "$here/lost"
      "$@" | head -c 30; echo '{"error":{"code":"agent_lost","message":"the exec ended without an exit code"}}'; exit 1; fi; fi
    if [ -f "$here/cut-looks" ]; then n=$(cat "$here/cut-looks"); "$@" | head -c "${n:-200000}"; exit 0; fi ;; esac
  exec "$@" ;;
destroy) shift; rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
resume) shift; echo "$1" >> "$here/resumed"; echo "${PILL_SANDBOX_TTL_S:--}" >> "$here/resumed-ttl"
  if [ -f "$here/fail-resume" ]; then echo '{"error":{"code":"rate_limited","message":"try later"}}'; exit 1; fi
  rm -f "$here/stopped"; [ -f "$here/wake-slow" ] && cp "$here/wake-slow" "$here/waking"
  s=starting; [ -f "$here/resume-says" ] && s=$(cat "$here/resume-says"); [ -f "$here/resume-then" ] && mv "$here/resume-then" "$here/resume-says"; echo "{\"id\":\"$1\",\"state\":\"$s\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

    fn lines(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn job_run(plugin: &Path, command: &str, asked: pill_proto::JobSandbox) -> JobRun {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = plugin.parent().unwrap();
        JobRun {
            program: plugin.to_path_buf(),
            env: secret_env(&[], SECRET),
            provider_id: "sbx_01JD0000000000000000000003".into(),
            provider: "Mock".into(),
            stop_action: false,
            job: format!("job_{}_{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            thread: "thr_01JD0000000000000000000009".into(),
            project: None,
            create: Vec::new(),
            command: command.into(),
            asked,
            folder: None,
            remove_folder_after_start: false,
            hidden: vec![SECRET.into()],
            secret_env: Vec::new(),
            plain_env: Vec::new(),
            start_asked: None,
            state_dir: dir.join("state").to_string_lossy().into_owned(),
            look_every: Duration::from_millis(40),
            running_within: RUNNING_WITHIN,
            read_most: READ_MOST,
            closed_inbound: None,
            default_image: None,
            pull_to: None,
            pull_spool: None,
            shape: Default::default(),
            resumes: false,
            active: None,
            on_kept: None,
        }
    }

    /// A job's sandbox is made with none of the provider account's
    /// environment and the provider's most closed inbound mode wherever its
    /// plugin takes them, whatever the provider (none is named here); a v1
    /// plugin's as before.
    #[test]
    fn a_jobs_sandbox_is_isolated_and_closed_wherever_its_plugin_takes_it() {
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", pill_proto::JobSandbox { timeout_s: Some(600), ..pill_proto::JobSandbox::default() });
        run.project = Some("prj_01JD0000000000000000000005".into());
        run.closed_inbound = Some("private-only".into());
        run.create = vec!["project".into(), "ttl".into()];
        let v1 = "create --image default --thread thr_01JD0000000000000000000009 --project prj_01JD0000000000000000000005 --ttl 1500";
        assert_eq!(run.create_args().unwrap().join(" "), v1, "a v1 plugin is never given an option it does not take");
        run.create = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        let job = run.job.clone();
        assert_eq!(run.create_args().unwrap().join(" "), format!("{v1} --job {job} --isolated --ephemeral --inbound private-only"));
        // A plugin that takes `--inbound` and names no mode: its default.
        run.closed_inbound = None;
        assert_eq!(run.create_args().unwrap().join(" "), format!("{v1} --job {job} --isolated --ephemeral"));
        run.create = Vec::new();
        assert_eq!(run.create_args().unwrap().join(" "), "create --image default --thread thr_01JD0000000000000000000009");
    }

    /// A sandbox destroyed as its job ends is made `--ephemeral`, only by a
    /// plugin that takes it. One the job keeps never is (it may stop and be
    /// resumed), nor a thread's own or a warm base's staging.
    #[test]
    fn only_a_sandbox_destroyed_with_its_job_is_ephemeral() {
        let said = |args: Vec<String>| args.iter().filter(|a| *a == "--ephemeral").count();
        let all: Vec<String> = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", pill_proto::JobSandbox::default());
        run.create = all.clone();
        assert_eq!(said(run.create_args().unwrap()), 1);
        // From a warm base too: the base is only read.
        run.asked.from = Some("rust-warm".into());
        assert_eq!(said(run.create_args().unwrap()), 1);
        // A plugin that does not name it is never given it.
        run.create.retain(|o| o != "ephemeral");
        assert_eq!(said(run.create_args().unwrap()), 0);
        run.create = all.clone();
        run.asked.keep = true;
        assert_eq!(said(run.create_args().unwrap()), 0, "a kept one may be resumed");
        let thread = ThreadSandbox { thread: "thr_1".into(), isolated: true, ..Default::default() };
        let staging = ThreadSandbox { ttl: Some(3_600), from: Some("rust-warm".into()), ..thread.clone() };
        for asked in [thread, staging] {
            assert_eq!(said(thread_create_args(&asked, &all).unwrap()), 0, "{asked:?}");
        }
        // A describe naming it keeps it.
        let d = described(&json!({ "api": 1, "name": "boat.dev", "create": ["ttl", "ephemeral", "never"], "fields": {} })).unwrap();
        assert_eq!(d.create, ["ttl", "ephemeral"]);
        assert!(described(&json!({ "api": 1, "name": "X", "create": "ephemeral", "fields": {} })).unwrap_err().contains("job, ephemeral)"));
    }

    /// A sandbox asked for is noted before it is, and until its answer is
    /// known: let go once made or refused, kept when lost or when its hub
    /// stops; never looked for while it is being asked, and never let go by
    /// a later answer about another of the same job's there.
    #[test]
    fn a_sandbox_asked_for_is_noted_until_its_answer_is_known() {
        let dir = std::env::temp_dir().join(format!("pill-hub-creating-{}-{}", std::process::id(), crate::now_ms()));
        let path = dir.join("data/sandbox-creating-jobs.json");
        let run = job_run(&dir.join("pill-sandbox-mock"), "true", pill_proto::JobSandbox::default());
        let on_disk = || PendingCreates::new(path.clone()).unanswered();
        let creating = PendingCreates::new(path.clone());
        // Asked, then answered.
        let asked = creating.note_creating(&run);
        assert_eq!(on_disk().iter().map(|p| (p.provider.as_str(), p.job.as_str(), p.thread.as_str())).collect::<Vec<_>>(), [(run.provider_id.as_str(), run.job.as_str(), run.thread.as_str())], "noted before it is asked");
        assert!(creating.asking(&run.provider_id, &run.job) && creating.unanswered().is_empty(), "never looked for while it is asked");
        creating.settle(&on_disk()[0]);
        assert_eq!(on_disk().len(), 1, "nor let go");
        asked.answered();
        assert!(on_disk().is_empty() && !creating.asking(&run.provider_id, &run.job));
        // Its runner gone with no answer: left noted.
        drop(creating.note_creating(&run));
        assert_eq!(creating.unanswered().len(), 1);
        // Asked again of the same provider, and answered: the first stays,
        // as of the latest ask.
        let first = creating.unanswered();
        std::thread::sleep(Duration::from_millis(5));
        creating.note_creating(&run).answered();
        let left = creating.unanswered();
        assert_eq!(left.len(), 1, "the first's answer never came");
        assert!(left[0].at_ms > first[0].at_ms && left[0].gen > first[0].gen, "{first:?} {left:?}");
        // Asked again, or its answer lost, in the same millisecond even:
        // what was read before settles nothing.
        creating.settle(&first[0]);
        assert_eq!(creating.unanswered(), left);
        let asked = creating.note_creating(&run);
        let while_asked = on_disk();
        asked.unanswered();
        assert!(on_disk()[0].gen > while_asked[0].gen && while_asked[0].gen > left[0].gen);
        creating.settle(&PendingCreate { at_ms: on_disk()[0].at_ms, ..while_asked[0].clone() });
        creating.settle(&left[0]);
        let left = creating.unanswered();
        assert_eq!(left.len(), 1);
        creating.settle(&left[0]);
        assert!(on_disk().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's own sandbox is noted as a job's is, by its thread; and a
    /// thread being made one, its own or its job's at any provider, is
    /// known to be, until each is answered or let go.
    #[test]
    fn a_thread_being_made_a_sandbox_is_known_until_it_is_answered() {
        let dir = std::env::temp_dir().join(format!("pill-hub-creating-thread-{}-{}", std::process::id(), crate::now_ms()));
        let run = job_run(&dir.join("pill-sandbox-mock"), "true", pill_proto::JobSandbox::default());
        let creating = PendingCreates::new(dir.join("data/pending.json"));
        let (own, jobs) = (creating.note_creating_thread("sbx_a", &run.thread), creating.note_creating(&run));
        assert!(creating.asking_thread(&run.thread) && !creating.asking_thread("thr_other"));
        own.answered();
        assert!(creating.asking_thread(&run.thread) && !creating.asking("sbx_a", &run.thread), "its job's still");
        jobs.answered();
        assert!(!creating.asking_thread(&run.thread) && creating.unanswered().is_empty());
        drop(creating.note_creating_thread("sbx_a", &run.thread));
        let left = creating.unanswered();
        assert!(!creating.asking_thread(&run.thread));
        assert_eq!(left.iter().map(|p| (p.provider.as_str(), p.job.as_str(), p.thread.as_str())).collect::<Vec<_>>(), [("sbx_a", run.thread.as_str(), run.thread.as_str())]);
        // Noted already: a binding found left says nothing more.
        creating.add(PendingCreate::of_thread("sbx_a", &run.thread, left[0].at_ms + 1));
        assert_eq!(creating.unanswered(), left);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the hub noted is none where nothing was ever noted, and never
    /// where it cannot be read or is not whole.
    #[test]
    fn notes_that_cannot_be_read_are_never_taken_for_none() {
        let dir = tempdir::Dir::new("unread-notes");
        let at = dir.0.join("notes.json");
        let (ledger, journal, creating) = (Ledger::new(at.clone()), ActiveJobs::new(at.clone()), PendingCreates::new(at.clone()));
        let read = || (ledger.try_all().map(|l| l.len()), journal.try_all().map(|j| j.len()), creating.any_at("sbx_a"));
        assert_eq!(read(), (Ok(0), Ok(0), Ok(false)), "none noted yet");
        std::fs::write(&at, "[{\"provider\":").unwrap();
        assert!(matches!(read(), (Err(_), Err(_), Err(_))), "cut short");
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        assert!(matches!(read(), (Err(_), Err(_), Err(_))), "not a file");
    }

    /// Only a refusal in a provider's own code, given before it makes
    /// anything, says that nothing was made.
    #[test]
    fn a_failed_create_surely_made_nothing_only_when_refused() {
        let coded = |code: &str| PluginError { code: Some(code.into()), message: "x".into(), transport: false, leaked: false };
        for code in ["invalid_input", "unsupported", SIZE_REFUSED, "unauthorized", "forbidden", "api_key_action_forbidden", "quota_exceeded", "rate_limited", " Rate_Limited "] {
            assert!(nothing_made(&coded(code)), "{code}");
        }
        for code in ["create_failed", "timeout", "capacity_exhausted", "bad_answer", "http_503", ""] {
            assert!(!nothing_made(&coded(code)), "{code}");
        }
        assert!(!nothing_made(&PluginError::transport("timed out".into())));
        assert!(!nothing_made(&PluginError { leaked: true, ..coded("forbidden") }));
        assert!(!nothing_made(&PluginError { code: None, ..coded("") }));
    }

    /// A warm base and a time to live are passed as asked, and refused,
    /// never left out, by a plugin that cannot keep them.
    #[test]
    fn a_jobs_warm_base_and_time_to_live_are_passed_or_refused_before_create() {
        let asked = pill_proto::JobSandbox { from: Some(" rust-warm ".into()), ttl_s: Some(7_200), keep: true, ..pill_proto::JobSandbox::default() };
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", asked);
        run.create = vec!["ttl".into(), "from".into()];
        assert_eq!(run.create_args().unwrap().join(" "), "create --image default --thread thr_01JD0000000000000000000009 --ttl 7200 --from rust-warm");
        run.create = vec!["ttl".into()];
        assert!(run.create_args().unwrap_err().contains("cannot start a sandbox from a warm base (`create --from`)"));
        run.create = vec!["from".into()];
        assert!(run.create_args().unwrap_err().contains("no time to live (`create --ttl`)"));
    }

    #[cfg(unix)]
    /// A job a plugin cannot make as asked is refused before `create` is
    /// called, as what was asked is wrong: it never fails over.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_job_its_plugin_cannot_make_as_asked_is_refused_before_create() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let asked = pill_proto::JobSandbox { from: Some("rust-warm".into()), ..pill_proto::JobSandbox::default() };
        let run = job_run(&plugin, "true", asked);
        let err = create_sandbox(&run).await.unwrap_err();
        assert!(!err.failover_eligible(), "{err:?}");
        assert!(err.said().contains("warm base"), "{}", err.said());
        assert!(lines(&dir.0.join("created-args")).is_empty(), "`create` was never called");
    }

    /// What a job printed, by stream.
    #[derive(Default, Clone)]
    struct Seen(Arc<Mutex<Vec<(pill_proto::wire::JobStream, String)>>>);

    impl Seen {
        fn text(&self, stream: pill_proto::wire::JobStream) -> String {
            self.0.lock().unwrap().iter().filter(|(s, _)| *s == stream).map(|(_, t)| t.as_str()).collect()
        }
        fn all(&self) -> String {
            self.0.lock().unwrap().iter().map(|(_, t)| t.as_str()).collect()
        }
    }

    async fn run_seen(run: &JobRun, stop: tokio::sync::watch::Receiver<bool>, ledger: Option<&Ledger>) -> (JobEnd, Seen) {
        let seen = Seen::default();
        let into = seen.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
        let end = run_job(run, &printed, stop, ledger).await;
        (end, seen)
    }

    fn no_stop() -> tokio::sync::watch::Receiver<bool> {
        tokio::sync::watch::channel(false).1
    }

    /// The thread the packs here are made for.
    const PACKS_FOR: &str = "thr_01JD0000000000000000000009";

    /// A folder packed as a thread's machine packs it, from `thread` (its
    /// folder), the machine's node keeping its data in `node`: as
    /// `pill-node` does, it gives the thread its own folder in its state
    /// and its own folder for archives there ([`node_folders`]). The pack's
    /// exit code, what it said, and its stderr.
    fn pack(thread: &Path, folder: Option<&str>, home: &Path, node: &Path) -> (Option<i32>, Option<(u64, String, String)>, String) {
        let (state, packs) = node_folders(node);
        pack_in(thread, folder, home, Some(&state), Some(&packs))
    }

    /// The thread's own folder in the state of a node whose data is `node`,
    /// and its own folder for archives there.
    fn node_folders(node: &Path) -> (PathBuf, PathBuf) {
        (node.join("threads").join(PACKS_FOR), node.join(pill_proto::sandbox_jobs::SANDBOX_PACKS_DIR).join(PACKS_FOR))
    }

    /// As [`pack`], from a node that gives the thread's own folder in its
    /// state (`state`), or none, and no folder for archives (a node from
    /// before them).
    fn pack_with_state(thread: &Path, folder: Option<&str>, home: &Path, state: Option<&Path>) -> (Option<i32>, Option<(u64, String, String)>, String) {
        pack_in(thread, folder, home, state, None)
    }

    /// As [`pack`], the node giving `state` and `packs`, or either not.
    fn pack_in(thread: &Path, folder: Option<&str>, home: &Path, state: Option<&Path>, packs: Option<&Path>) -> (Option<i32>, Option<(u64, String, String)>, String) {
        use pill_proto::sandbox_jobs::{SANDBOX_PACKS_VAR, THREAD_STATE_VAR};
        let mut sh = std::process::Command::new("sh");
        sh.arg("-c").arg(pill_proto::sandbox_jobs::pack_line(folder, PACKS_FOR, "sandbox-test.tgz")).current_dir(thread).env("HOME", home).env_remove(THREAD_STATE_VAR).env_remove(SANDBOX_PACKS_VAR).env_remove(pill_proto::sandbox_jobs::SANDBOX_PACKER_VAR);
        if let Some(state) = state {
            sh.env(THREAD_STATE_VAR, state);
        }
        if let Some(packs) = packs {
            sh.env(SANDBOX_PACKS_VAR, packs);
        }
        let out = sh.output().unwrap();
        (out.status.code(), pill_proto::sandbox_jobs::pack_said(&String::from_utf8_lossy(&out.stdout)), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// The files a packed folder's archive holds, by their names as
    /// unpacked (whatever they hold), sorted; a link is a name, never
    /// followed.
    fn unpacked(archive: &str) -> Vec<String> {
        let into = tempdir::Dir::new("unpacked");
        let out = std::process::Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(&into.0).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        fn walk(dir: &Path, root: &Path, into: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                    walk(&path, root, into);
                } else {
                    into.push(path.strip_prefix(root).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut names = Vec::new();
        walk(&into.0, &into.0, &mut names);
        names.sort();
        names
    }

    /// The names a packed folder's archive holds, sorted, files only.
    fn names_in(archive: &str) -> Vec<String> {
        let out = std::process::Command::new("tar").args(["-tzf", archive]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim_start_matches("./").to_owned()).filter(|l| !l.is_empty() && !l.ends_with('/')).collect();
        names.sort();
        names
    }

    fn sha256_hex(path: &str) -> String {
        use sha2::Digest;
        crate::keys::hex(&sha2::Sha256::digest(std::fs::read(path).unwrap()))
    }

    use pill_proto::wire::JobStream::{Stderr, Stdout};
    use pill_proto::JobState;

    #[cfg(unix)]
    /// Track 3: a sandbox job given secrets has each as its variable, read
    /// from a file sent on the start's stdin and removed before the command
    /// runs: never in an argument, the command's own file or left behind,
    /// and never shown in what it prints.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_jobs_secrets_are_its_env_alone_and_never_left_or_shown() {
        const GIVEN: &str = "ghp_track3-sandbox-given-0123456789";
        const LINES: &str = "-----BEGIN KEY-----\nline 'two'\n-----END KEY-----\n";
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let mut run = job_run(&plugin, "", pill_proto::JobSandbox::default());
        let job_dir = run.dir();
        run.command = format!(
            "echo \"gh=$GH_TOKEN\"; printf '%s' \"$DEPLOY_KEY\" | sha256sum | cut -c1-16; \
             if [ -e {d}/env ]; then echo env-left; else echo env-gone; fi; \
             p=sandbox-given; if grep -q \"track3-$p\" {d}/cmd; then echo in-cmd; else echo not-in-cmd; fi; \
             if ps -eo args 2>/dev/null | grep -q '[g]hp_track3'; then echo in-ps; else echo not-in-ps; fi",
            d = sh_quote(&job_dir)
        );
        run.secret_env = vec![("GH_TOKEN".into(), GIVEN.into()), ("DEPLOY_KEY".into(), LINES.into())];
        run.hidden.push(GIVEN.into());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let out = seen.text(Stdout);
        assert!(out.contains("gh=[redacted]"), "given and hidden: {out}");
        assert!(!seen.all().contains(GIVEN), "{}", seen.all());
        use sha2::Digest;
        let want = crate::keys::hex(&sha2::Sha256::digest(LINES.as_bytes()));
        assert!(out.contains(&want[..16]), "several lines, whole, the last line break too: {out}");
        for said in ["env-gone", "not-in-cmd", "not-in-ps"] {
            assert!(out.contains(said), "{said}: {out}");
        }
        // The plugin was never given a value as an argument.
        let looked = std::fs::read_to_string(dir.0.join("looked")).unwrap_or_default();
        assert!(!looked.contains(GIVEN));
        // With none given, the start line reads no stdin and sources nothing.
        let plain = start_line("/tmp/pill-job-x", "true", None, false);
        assert!(!plain.contains("/env") && !plain.contains("umask"), "{plain}");
        let given = start_line("/tmp/pill-job-x", "true", None, true);
        assert!(given.contains("umask 077") && given.contains("rm -f \"$2/env\""), "{given}");
        // Removed on the run shell's way out, whatever stops it, and on
        // every way out of the start line that starts nothing.
        assert!(given.contains("trap \"rm -f \\\"$2/env\\\"\" EXIT; cd "), "{given}");
        assert!(given.contains("> \"$d/cmd\" || { rm -f \"$d/env\"; exit 1; }"), "{given}");
        assert!(given.contains("{ rm -f \"$d/env\"; echo 'the command did not start'"), "{given}");
        let run = JobRun { secret_env: vec![("GH_TOKEN".into(), GIVEN.into())], ..job_run(&plugin, "true", pill_proto::JobSandbox::default()) };
        let shown = format!("{run:?}");
        assert!(shown.contains("GH_TOKEN") && !shown.contains(GIVEN), "{shown}");
        assert_eq!(String::from_utf8(env_file(&[("A".into(), "it's".into())])).unwrap(), "export A='it'\\''s'\n");
    }

    #[cfg(unix)]
    /// P0-B.1: where in Git a job's folder was packed from is given its
    /// command as plain variables: shown in what it prints, never redacted,
    /// never sent on the start's stdin; never over one the sandbox has
    /// already (an empty one too), and the command's own assignment wins.
    /// Beside secrets, each is given as it is.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_job_is_given_its_git_provenance_as_plain_variables() {
        use pill_proto::sandbox_jobs::PackGit;
        let (head, tree) = ("a".repeat(40), "b".repeat(40));
        let git = PackGit { head: Some(head.clone()), tree: Some(tree.clone()), dirty: true, dirty_paths: Vec::new() };
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let show = "echo \"head=${PILL_JOB_GIT_HEAD-unset} tree=${PILL_JOB_GIT_TREE-unset} dirty=${PILL_JOB_GIT_DIRTY-unset}\"";
        let mut run = job_run(&plugin, show, pill_proto::JobSandbox::default());
        run.plain_env = git.env_vars();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), format!("head={head} tree={tree} dirty=1\n"), "never redacted: {}", seen.all());
        let looked = std::fs::read_to_string(dir.0.join("looked")).unwrap_or_default();
        assert!(!looked.contains(&head), "never an argument of a look");

        // An unborn HEAD: only whether it is dirty. None: nothing is set.
        let mut run = job_run(&plugin, show, pill_proto::JobSandbox::default());
        run.plain_env = PackGit { head: None, tree: None, dirty: false, dirty_paths: Vec::new() }.env_vars();
        let (_, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(seen.text(Stdout), "head=unset tree=unset dirty=0\n", "{}", seen.all());
        let run = job_run(&plugin, show, pill_proto::JobSandbox::default());
        let (_, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(seen.text(Stdout), "head=unset tree=unset dirty=unset\n", "{}", seen.all());

        // One the sandbox has already, an empty one too, is never set over;
        // the command's own assignment wins.
        let mut run = job_run(&plugin, &format!("{show}; PILL_JOB_GIT_DIRTY=mine sh -c 'echo \"own=$PILL_JOB_GIT_DIRTY\"'"), pill_proto::JobSandbox::default());
        run.env.push(("PILL_JOB_GIT_HEAD".into(), "from-sandbox".into()));
        run.env.push(("PILL_JOB_GIT_TREE".into(), String::new()));
        run.plain_env = git.env_vars();
        let (_, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(seen.text(Stdout), "head=from-sandbox tree= dirty=1\nown=mine\n", "{}", seen.all());

        // Beside secrets: each given, the secret hidden, the Git ones shown;
        // a secret of the same name stands.
        const GIVEN: &str = "ghp_p0b1-sandbox-given-0123456789";
        let mut run = job_run(&plugin, &format!("{show}; echo \"gh=$GH_TOKEN\""), pill_proto::JobSandbox::default());
        run.secret_env = vec![("GH_TOKEN".into(), GIVEN.into()), ("PILL_JOB_GIT_DIRTY".into(), "secret-says".into())];
        run.hidden.push(GIVEN.into());
        run.plain_env = git.env_vars();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), format!("head={head} tree={tree} dirty=secret-says\ngh=[redacted]\n"), "{}", seen.all());

        // The lines themselves: a name `sh` cannot set, or a NUL, is left
        // out; values are quoted; a job given no secrets reads no stdin.
        let exports = plain_exports(&[("OK_1".into(), "it's".into()), ("1BAD".into(), "x".into()), ("BAD-NAME".into(), "x".into()), ("NUL".into(), "a\0b".into()), (String::new(), "x".into())]);
        assert_eq!(exports, "if [ -z \"${OK_1+x}\" ]; then OK_1='it'\\''s'; export OK_1; fi\n");
        let plain = start_line_with_env("/tmp/pill-job-x", "true", None, &git.env_vars(), false);
        assert!(!plain.contains("/env") && !plain.contains("umask") && !plain.contains(&head), "in the command's own file, base64, never the line: {plain}");
        assert_eq!(start_line("/tmp/pill-job-x", "true", None, false), start_line_with_env("/tmp/pill-job-x", "true", None, &[], false));
    }

    #[cfg(unix)]
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_job_is_made_sent_its_folder_run_and_destroyed() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::write(work.join("src/hello.txt"), "from the folder\n").unwrap();
        let (code, said, err) = pack(&dir.0, Some(&work.to_string_lossy()), &dir.0, &dir.0.join("node"));
        let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let mut run = job_run(&plugin, "cat src/hello.txt; echo \"it's 'quoted'\"; echo oops >&2; exit 3", pill_proto::JobSandbox::default());
        run.folder = Some(PathBuf::from(archive));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: Some(3), reason: None, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "from the folder\nit's 'quoted'\n");
        let err = seen.text(Stderr);
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1);
        for said in [format!("sandbox: made {} on Mock", made[0]), "sandbox: sent the folder".into(), "oops\n".into(), format!("sandbox: destroyed {}", made[0])] {
            assert!(err.contains(&said), "{said:?} in {err}");
        }
        assert_eq!(lines(&dir.0.join("destroyed")), made, "the sandbox it made is destroyed");
        assert!(ledger.all().is_empty(), "nothing is left noted");
        assert_eq!(std::fs::read_dir(dir.0.join("boxes")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    /// A folder that cannot be unpacked fails the job in words, and the
    /// sandbox is destroyed all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_that_cannot_be_unpacked_fails_the_job_in_words() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = dir.0.join("broken.tgz");
        std::fs::write(&archive, b"not a tar at all, nor gzip").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: Some(UNPACK_FAILED), reason: Some("The folder could not be unpacked in the sandbox".into()), fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        assert!(!seen.text(Stdout).contains("never"));
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    // ------------------------------------------- kept-sandbox uploads

    /// A folder's archive (gzipped tar) at `at` holding `files`, each
    /// holding its own name and a line break. `tar::Builder::append_data`
    /// drops a leading `./` from a name, so a header that keeps it (as a
    /// tar run from the folder writes it) is made by [`tgz_raw`].
    fn tgz(at: &Path, files: &[&str]) -> PathBuf {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(at).unwrap(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for name in files {
            let body = format!("{}\n", name.trim_start_matches("./"));
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            tar.append_data(&mut header, name, body.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        at.to_path_buf()
    }

    /// A job in the kept sandbox `sb-kept`, sent `archive` (or no folder).
    fn kept_job(plugin: &Path, command: &str, archive: Option<PathBuf>) -> JobRun {
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(plugin, command, named);
        run.folder = archive;
        run
    }

    /// Every file and folder under `root`, relative to it, sorted; a
    /// folder's name ends with `/`.
    fn tree(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, into: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                    into.push(format!("{name}/"));
                    walk(&path, root, into);
                } else {
                    into.push(name);
                }
            }
        }
        let mut all = Vec::new();
        walk(root, root, &mut all);
        all.sort();
        all
    }

    fn set_of(files: &[&str]) -> std::collections::BTreeSet<String> {
        files.iter().map(|f| f.trim_start_matches("./").to_owned()).collect()
    }

    #[cfg(unix)]
    /// A kept sandbox sent a folder again loses the files the folder sent
    /// before held and this one does not, nested ones and the folders they
    /// leave empty too, before it is unpacked; what a build made there
    /// (`node_modules`, `target`, a file beside a removed one) stays, and
    /// nothing of the hub's is left in the work folder.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_sent_a_folder_again_loses_the_files_it_no_longer_holds() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let rev_a = ["./keep.txt", "./gone.txt", "src/old/a.ts", "src/old/deep/b.ts", "src/stay/x.ts", "lib/mixed/t.ts"];
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &rev_a)));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: warning: no prior upload manifest for sb-kept; files deleted since an earlier upload may still remain\n"), "{}", seen.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&rev_a)));
        // What a build made in the sandbox.
        for made in ["node_modules/pkg/index.js", "target/debug/bin", "lib/mixed/untracked.o"] {
            std::fs::create_dir_all(work.join(made).parent().unwrap()).unwrap();
            std::fs::write(work.join(made), "built\n").unwrap();
        }
        let rev_b = ["keep.txt", "src/stay/x.ts", "src/new.ts"];
        let run = kept_job(&plugin, "cat src/new.ts", Some(tgz(&dir.0.join("b.tgz"), &rev_b)));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "src/new.ts\n");
        assert!(seen.text(Stderr).contains("sandbox: pruning 4 stale file(s) from previous upload\n"), "{}", seen.all());
        assert!(!seen.text(Stderr).contains("no prior upload manifest"), "{}", seen.all());
        let want = [
            "keep.txt", "lib/", "lib/mixed/", "lib/mixed/untracked.o", "node_modules/", "node_modules/pkg/", "node_modules/pkg/index.js", "src/", "src/new.ts", "src/stay/", "src/stay/x.ts", "target/", "target/debug/", "target/debug/bin",
        ];
        assert_eq!(tree(&work), want);
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&rev_b)));
        // Nothing of the job's is left beside its files in the sandbox.
        let left: Vec<String> = std::fs::read_dir(dir.0.join("state")).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        assert!(left.iter().all(|f| !f.ends_with(".prune") && !f.ends_with(".b64")), "{left:?}");
        // Sent the same again, nothing is pruned or said.
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("b2.tgz"), &rev_b)));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(!seen.text(Stderr).contains("pruning") && !seen.text(Stderr).contains("warning"), "{}", seen.all());
        assert_eq!(tree(&work), want);
    }

    #[cfg(unix)]
    /// A file that became a folder, and a folder that became a file, are
    /// unpacked cleanly in a kept sandbox sent the folder again.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_file_that_became_a_folder_and_back_unpacks_cleanly_in_a_kept_sandbox() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["x", "a/b.txt"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let run = kept_job(&plugin, "cat x/y.txt a", Some(tgz(&dir.0.join("b.tgz"), &["x/y.txt", "a"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "x/y.txt\na\n");
        assert_eq!(tree(&dir.0.join("boxes/sb-kept")), ["a", "x/", "x/y.txt"]);
        // And back again.
        let run = kept_job(&plugin, "cat x a/b.txt", Some(tgz(&dir.0.join("c.tgz"), &["x", "a/b.txt"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "x\na/b.txt\n");
        assert_eq!(tree(&dir.0.join("boxes/sb-kept")), ["a/", "a/b.txt", "x"]);
    }

    #[cfg(unix)]
    /// Files whose names hold spaces, quotes, `$`, backticks, `;`, a
    /// leading `-` or UTF-8 are pruned as named, and none is ever run as
    /// shell.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn files_with_any_name_are_pruned_safely() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let odd = ["sp ace.txt", "it's.txt", "$HOME.txt", "back`touch injected-a`tick.txt", "$(touch injected-b).txt", "semi;touch injected-c", "-rf", "-- x", "ünï/çødé.txt", "a\"b\\c.txt", "new\nline.txt"];
        let mut rev_a: Vec<&str> = odd.to_vec();
        rev_a.push("keep.txt");
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &rev_a)));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(tree(&work).len(), odd.len() + 2, "all unpacked: {:?}", tree(&work));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("b.tgz"), &["keep.txt"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains(&format!("sandbox: pruning {} stale file(s)", odd.len())), "{}", seen.all());
        assert_eq!(tree(&work), ["keep.txt"]);
        assert!(!dir.0.join("injected-a").exists() && !dir.0.join("state/injected-a").exists());
    }

    #[cfg(unix)]
    /// A job sent no folder between two that are changes nothing noted:
    /// the second still removes what the first held and it does not.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_sent_no_folder_between_keeps_what_was_noted() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["one", "two"])));
        assert_eq!(run_seen(&run, no_stop(), Some(&ledger)).await.0.state, JobState::Done);
        let mut run = kept_job(&plugin, "touch built", None);
        run.asked.upload = false;
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(!seen.text(Stderr).contains("warning"), "{}", seen.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&["one", "two"])));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("b.tgz"), &["one"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: pruning 1 stale file(s)"), "{}", seen.all());
        assert_eq!(tree(&work), ["built", "one"]);
    }

    #[cfg(unix)]
    /// What was noted outlives the hub: one started again (a new ledger on
    /// the same file) still prunes what the folder sent before held.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_sent_is_noted_across_a_hub_restart() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        let path = dir.0.join("data/sandbox-jobs.json");
        {
            let ledger = Ledger::new(path.clone());
            let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["one", "two/three"])));
            assert_eq!(run_seen(&run, no_stop(), Some(&ledger)).await.0.state, JobState::Done);
        }
        let ledger = Ledger::new(path);
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("b.tgz"), &["one"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: pruning 1 stale file(s)"), "{}", seen.all());
        assert_eq!(tree(&work), ["one"]);
    }

    #[cfg(unix)]
    /// A kept sandbox sent folders before any was noted (from before
    /// manifests) says once that what was deleted since may remain, and
    /// notes what it is sent, so the next folder sent prunes as it should.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_from_before_manifests_warns_once_then_prunes() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        // Sent before anything was noted.
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["old", "b1", "b2"])));
        assert_eq!(run_seen(&run, no_stop(), None).await.0.state, JobState::Done);
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("b.tgz"), &["b1", "b2"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stderr).matches("no prior upload manifest for sb-kept").count(), 1, "{}", seen.all());
        assert!(!seen.text(Stderr).contains("pruning"), "{}", seen.all());
        assert_eq!(tree(&work), ["b1", "b2", "old"], "what was deleted before it was noted may remain");
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("c.tgz"), &["b1"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: pruning 1 stale file(s)") && !seen.text(Stderr).contains("warning"), "{}", seen.all());
        assert_eq!(tree(&work), ["b1", "old"]);
    }

    #[cfg(unix)]
    /// A folder that cannot be unpacked in a kept sandbox fails the job as
    /// before and leaves what was noted as it was; a job that never got
    /// past its start being confirmed notes what it may have added too.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_not_unpacked_in_a_kept_sandbox_leaves_what_was_noted() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["one", "two"])));
        assert_eq!(run_seen(&run, no_stop(), Some(&ledger)).await.0.state, JobState::Done);
        let broken = dir.0.join("broken.tgz");
        std::fs::write(&broken, b"not a tar at all, nor gzip").unwrap();
        let run = kept_job(&plugin, "echo never", Some(broken));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: Some(UNPACK_FAILED), reason: Some("The folder could not be unpacked in the sandbox".into()), fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&["one", "two"])));
        // Its command lost once started (its files removed): what it may
        // have added is noted beside what was, never narrowed to its own.
        let mut run = kept_job(&plugin, "", Some(tgz(&dir.0.join("b.tgz"), &["one", "three"])));
        run.command = format!("rm -rf {}; sleep 5", sh_quote(&run.dir()));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&["one", "two", "three"])));
    }

    #[cfg(unix)]
    /// A sandbox made for a job and destroyed leaves nothing noted; one
    /// kept is noted until it is let go (`Ledger::remove`), and a note no
    /// folder was sent with for long is let go on the next write.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_destroyed_sandbox_leaves_nothing_noted() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let manifests = dir.0.join("data").join(UPLOAD_MANIFESTS_DIR);
        let count = || std::fs::read_dir(&manifests).map(|d| d.count()).unwrap_or(0);
        let mut run = job_run(&plugin, "true", pill_proto::JobSandbox::default());
        run.folder = Some(tgz(&dir.0.join("a.tgz"), &["one"]));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(count(), 0, "a sandbox destroyed after its job is never noted");
        let mut run = job_run(&plugin, "true", pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() });
        run.folder = Some(tgz(&dir.0.join("b.tgz"), &["one", "two"]));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(!seen.text(Stderr).contains("warning"), "a sandbox made now starts from nothing: {}", seen.all());
        let made = lines(&dir.0.join("made"));
        let kept = made.last().unwrap();
        assert_eq!(ledger.upload_manifest(&run.provider_id, kept), Some(set_of(&["one", "two"])));
        assert_eq!(count(), 1);
        ledger.remove(&run.provider_id, kept);
        assert_eq!(ledger.upload_manifest(&run.provider_id, kept), None);
        assert_eq!(count(), 0);
        // A note left untouched past its time goes on the next write.
        ledger.set_upload_manifest(&run.provider_id, "sb-gone", &set_of(&["x"]));
        let old = ledger.manifest_path(&run.provider_id, "sb-gone");
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(std::time::SystemTime::now() - UPLOAD_MANIFEST_KEPT - Duration::from_secs(60)).unwrap();
        ledger.set_upload_manifest(&run.provider_id, "sb-fresh", &set_of(&["y"]));
        assert!(!old.exists());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-fresh"), Some(set_of(&["y"])));
        // Another provider's sandbox of the same id is another note.
        assert_eq!(ledger.upload_manifest("sbx_01JD0000000000000000000004", "sb-fresh"), None);
    }

    /// An archive's paths, as tar unpacks them; and the prune script's
    /// lines: files by folder, at most 64 a line, then the folders they
    /// leave empty deepest first, none the new folder still has files in.
    #[test]
    fn archive_paths_are_normalized_and_the_prune_script_is_shaped() {
        assert_eq!(archive_path(b"./a//b/./c/"), Some("a/b/c".into()));
        assert_eq!(archive_path(b"././x"), Some("x".into()));
        let refused: [&[u8]; 8] = [b"/etc/passwd", b"a/../b", b"..", b"", b".", b"./", b"a\0b", b"\xff"];
        for refused in refused {
            assert_eq!(archive_path(refused), None, "{refused:?}");
        }
        let dir = tempdir::Dir::new("archive-files");
        let at = tgz(&dir.0.join("a.tgz"), &["./x", "d/y", "./d/e/z"]);
        assert_eq!(archive_files(&at), Some(set_of(&["x", "d/y", "d/e/z"])));
        std::fs::write(dir.0.join("bad.tgz"), b"nope").unwrap();
        assert_eq!(archive_files(&dir.0.join("bad.tgz")), None);
        assert_eq!(archive_files(&dir.0.join("missing.tgz")), None);
        let mut stale: std::collections::BTreeSet<String> = (0..70).map(|n| format!("many/f{n:02}")).collect();
        stale.extend(["top", "a/b/c/deep", "a/side", "kept/old"].map(String::from));
        let script = prune_script(&stale, &set_of(&["kept/new"]));
        let lines: Vec<&str> = script.lines().collect();
        assert!(lines.contains(&"_pill_f '.' './top'"), "{script}");
        assert!(lines.contains(&"_pill_f './a/b/c' './a/b/c/deep'"), "{script}");
        let many: Vec<&&str> = lines.iter().filter(|l| l.starts_with("_pill_f './many'")).collect();
        assert_eq!(many.len(), 2, "{script}");
        assert_eq!(many[0].matches("'./many/f").count(), PRUNE_PER_LINE);
        assert_eq!(lines.last(), Some(&"_pill_d './a/b/c' './a/b' './a' './many'"), "{script}");
        assert!(!script.contains("rm -rf") && !script.contains("rmdir -- './kept'"), "{script}");
    }

    /// As [`tgz`], every name written into its header byte for byte (a
    /// folder's when it ends with `/`), a leading `./` kept.
    fn tgz_raw(at: &Path, names: &[&str]) -> PathBuf {
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(at).unwrap(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for name in names {
            let dir = name.ends_with('/');
            let body = if dir { String::new() } else { format!("{}\n", name.trim_start_matches("./")) };
            let mut header = tar::Header::new_ustar();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(if dir { tar::EntryType::Directory } else { tar::EntryType::Regular });
            header.set_size(body.len() as u64);
            header.set_mode(if dir { 0o755 } else { 0o644 });
            header.set_mtime(0);
            header.set_cksum();
            tar.append(&header, body.as_bytes()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
        at.to_path_buf()
    }

    /// An archive whose headers really start `./` (as a tar run in the
    /// folder writes them) is listed by the paths tar unpacks, its
    /// folders left out.
    #[test]
    fn an_archives_dot_slash_headers_are_listed_as_tar_unpacks_them() {
        let dir = tempdir::Dir::new("archive-dot-slash");
        let at = tgz_raw(&dir.0.join("a.tgz"), &["./", "./x", "./d/", "./d/y", ".//d/./e/z", "plain"]);
        let mut raw = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(&at).unwrap()));
        let heads: Vec<Vec<u8>> = raw.entries().unwrap().map(|e| e.unwrap().path_bytes().into_owned()).collect();
        assert_eq!(heads.iter().filter(|h| h.starts_with(b"./")).count(), 5, "{heads:?}");
        assert_eq!(archive_files(&at), Some(set_of(&["x", "d/y", "d/e/z", "plain"])));
        // As a system tar run in the folder writes it, where there is one.
        let src = dir.0.join("src");
        std::fs::create_dir_all(src.join("d")).unwrap();
        std::fs::write(src.join("x"), "x").unwrap();
        std::fs::write(src.join("d/y"), "y").unwrap();
        let sys = dir.0.join("sys.tgz");
        if std::process::Command::new("tar").arg("-czf").arg(&sys).arg(".").current_dir(&src).status().is_ok_and(|s| s.success()) {
            assert_eq!(archive_files(&sys), Some(set_of(&["x", "d/y"])));
        }
    }

    /// Pruning asked for that cannot be decoded or run (its file missing,
    /// or not base64) fails the unpack as one that could not be unpacked,
    /// the mark left, so nothing noted is narrowed; one that runs removes
    /// what it names first, whichever flag the sandbox's `base64` decodes
    /// with, and leaves none of its files.
    #[cfg(unix)]
    #[test]
    fn pruning_that_cannot_run_fails_the_unpack() {
        let dir = tempdir::Dir::new("unpack-prune");
        let src = dir.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        let tgz = dir.0.join("a.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).arg("a.txt").status().unwrap().success());
        let tgz = std::fs::read(&tgz).unwrap();
        let run = |name: &str, prune: Option<&[u8]>, prelude: &str| {
            let at = dir.0.join(name);
            let (job, work) = (at.join("job"), at.join("work"));
            std::fs::create_dir_all(&job).unwrap();
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("stale.txt"), "old").unwrap();
            let sent = at.join("sent.b64");
            std::fs::write(&sent, crate::pictures::base64_encode(&tgz)).unwrap();
            let p = at.join("sent.prune");
            if let Some(body) = prune {
                std::fs::write(&p, body).unwrap();
            }
            let line = format!("{prelude}{}echo ran", unpack_first(&job.to_string_lossy(), &sent.to_string_lossy(), Some(p.to_string_lossy().as_ref())));
            let out = std::process::Command::new("sh").arg("-c").arg(line).current_dir(&work).output().unwrap();
            (out, job, work, p)
        };
        let script = prune_script(&set_of(&["stale.txt"]), &set_of(&["a.txt"]));
        let good = crate::pictures::base64_encode(script.as_bytes());
        for prelude in ["", OLD_MAC_BASE64] {
            let (out, job, work, p) = run(&format!("good{}", prelude.len()), Some(good.as_bytes()), prelude);
            assert!(out.status.success(), "{prelude:?}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
            assert!(!work.join("stale.txt").exists() && work.join("a.txt").exists());
            assert!(!p.exists() && !job.join("prune").exists() && !job.join(UNPACK_MARK).exists());
        }
        let not_a_script = crate::pictures::base64_encode(b"(((\n");
        for (name, prune) in [("missing", None), ("corrupt", Some(&b"!!! not base64 !!!"[..])), ("not-a-script", Some(not_a_script.as_bytes()))] {
            let (out, job, work, p) = run(name, prune, "");
            assert_eq!(out.status.code(), Some(UNPACK_FAILED), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "", "{name}: the command never ran");
            assert!(String::from_utf8_lossy(&out.stderr).ends_with("sandbox: stale files could not be pruned before unpack\n"), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(job.join(UNPACK_MARK).exists(), "{name}");
            assert!(!p.exists() && !job.join("prune").exists(), "{name}");
            assert!(!work.join("a.txt").exists(), "{name}: nothing unpacked");
        }
    }

    /// A folder said sent whose archive never arrived fails the unpack as
    /// one that could not be unpacked, the mark left and the command never
    /// run, and a prune sent for it is removed unrun.
    #[cfg(unix)]
    #[test]
    fn a_folder_whose_archive_is_missing_fails_the_unpack() {
        let dir = tempdir::Dir::new("unpack-missing");
        for (name, pruned) in [("plain", false), ("with-prune", true)] {
            let at = dir.0.join(name);
            let (job, work) = (at.join("job"), at.join("work"));
            std::fs::create_dir_all(&job).unwrap();
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("stale.txt"), "old").unwrap();
            let sent = at.join("sent.b64");
            let p = at.join("sent.prune");
            let prune = pruned.then(|| {
                let script = prune_script(&set_of(&["stale.txt"]), &set_of(&["a.txt"]));
                std::fs::write(&p, crate::pictures::base64_encode(script.as_bytes())).unwrap();
                p.to_string_lossy().into_owned()
            });
            let line = format!("{}echo ran", unpack_first(&job.to_string_lossy(), &sent.to_string_lossy(), prune.as_deref()));
            let out = std::process::Command::new("sh").arg("-c").arg(line).current_dir(&work).output().unwrap();
            assert_eq!(out.status.code(), Some(UNPACK_FAILED), "{name}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "", "{name}: the command never ran");
            assert_eq!(String::from_utf8_lossy(&out.stderr), "sandbox: the folder could not be unpacked\n", "{name}");
            assert!(job.join(UNPACK_MARK).exists(), "{name}");
            assert!(!p.exists() && !job.join("prune").exists(), "{name}: no prune left behind");
            assert!(work.join("stale.txt").exists(), "{name}: the prune never ran");
        }
    }

    /// A prune script whose work folder's real path cannot be read (`pwd
    /// -P` fails: here a shell whose `pwd` always does, since a shell may
    /// answer from `$PWD` for a folder gone from under it) exits 1, never
    /// 0, removing nothing, so the unpack it runs in fails rather than
    /// narrow what is noted to a folder never pruned.
    #[cfg(unix)]
    #[test]
    fn a_prune_that_cannot_find_its_work_folder_fails() {
        let script = prune_script(&set_of(&["stale.txt"]), &set_of(&["a.txt"]));
        assert!(script.starts_with("_pill_w=$(pwd -P) || exit 1\n"), "{script}");
        let dir = tempdir::Dir::new("prune-no-pwd");
        let work = dir.0.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("stale.txt"), "old").unwrap();
        let file = dir.0.join("prune.sh");
        std::fs::write(&file, &script).unwrap();
        let run = |prelude: &str| std::process::Command::new("sh").arg("-c").arg(format!("{prelude}. \"$1\"; echo past")).arg("pill-test").arg(&file).current_dir(&work).output().unwrap();
        let out = run("pwd() { return 1; }; ");
        assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "it ends there");
        assert!(work.join("stale.txt").exists(), "nothing removed");
        // Its real path read, the same script prunes as it should.
        let out = run("");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(!work.join("stale.txt").exists());
    }

    /// Review 2 P2-R1: job A reads what was noted (and its generation) and
    /// computes its prune; job B, sent another folder, starts and ends in
    /// between; then A's start is noted. A's start is never given a
    /// generation to narrow by, so its end leaves what B sent noted (and
    /// so pruned by the next folder sent there), its own files added.
    #[test]
    fn a_start_noted_after_another_folder_never_narrows_what_that_sent() {
        let dir = tempdir::Dir::new("upload-gen-race");
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let (provider, sandbox) = ("sbx_01JD0000000000000000000001", "sb-kept");
        let base = ledger.set_upload_manifest(provider, sandbox, &set_of(&["a", "b"]));
        // 1. A reads what was noted, at its generation.
        let (prev_a, seen_a) = ledger.upload_manifest_with_gen(provider, sandbox).unwrap();
        assert_eq!((prev_a, seen_a), (set_of(&["a", "b"]), base));
        // 2. B reads the same, and its start is noted: still that generation.
        let curr_b = set_of(&["a", "b", "d"]);
        let (_, seen_b) = ledger.upload_manifest_with_gen(provider, sandbox).unwrap();
        let started_b = ledger.note_upload_start(provider, sandbox, &curr_b, Some(seen_b)).expect("B's start finds what it read");
        assert!(started_b > base);
        // 3. B ends, unpacked whole: narrowed to exactly its own.
        ledger.note_upload_end(provider, sandbox, &curr_b, started_b);
        assert_eq!(ledger.upload_manifest(provider, sandbox), Some(curr_b.clone()));
        // 4. A's start: what it read is no longer what is noted. Its files
        // are noted all the same, never fewer; no generation is given back.
        let curr_a = set_of(&["a", "b", "c"]);
        assert_eq!(ledger.note_upload_start(provider, sandbox, &curr_a, Some(seen_a)), None);
        assert_eq!(ledger.upload_manifest(provider, sandbox), Some(set_of(&["a", "b", "c", "d"])));
        // 5. A ends: with no generation it narrows nothing, so `d` (on disk,
        // never in A's prune) is still noted for the next folder to prune.
        assert_eq!(ledger.upload_manifest(provider, sandbox), Some(set_of(&["a", "b", "c", "d"])));
        // A note let go in between is found as well: expected some, none noted.
        ledger.clear_upload_manifest(provider, sandbox);
        assert_eq!(ledger.note_upload_start(provider, sandbox, &curr_a, Some(seen_a)), None);
        // And nothing noted, nothing noted still: the start is its own.
        ledger.clear_upload_manifest(provider, sandbox);
        assert!(ledger.note_upload_start(provider, sandbox, &curr_a, None).is_some());
    }

    /// A note let go (the sandbox destroyed, or a folder whose files could
    /// not be read) and made again never comes back to a generation a job
    /// still running took for its start, in this ledger or another one at
    /// another path: that job's end adds its files, never narrows to them.
    #[test]
    fn a_note_let_go_and_made_again_never_reuses_a_started_generation() {
        let dir = tempdir::Dir::new("upload-gen-aba");
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let (provider, sandbox) = ("sbx_01JD0000000000000000000001", "sb-kept");
        let made = ledger.set_upload_manifest(provider, sandbox, &set_of(&[]));
        let curr_a = set_of(&["a"]);
        let started_a = ledger.note_upload_start(provider, sandbox, &curr_a, Some(made)).unwrap();
        ledger.clear_upload_manifest(provider, sandbox);
        // Made again, as many times as the old count (from 1) would take to
        // reach A's generation: never that one, always above it.
        let mut gens = Vec::new();
        gens.push(ledger.set_upload_manifest(provider, sandbox, &set_of(&["x"])));
        for _ in 0..3 {
            let (_, seen) = ledger.upload_manifest_with_gen(provider, sandbox).unwrap();
            gens.push(ledger.note_upload_start(provider, sandbox, &set_of(&["x"]), Some(seen)).unwrap());
        }
        let other = Ledger::new(dir.0.join("other/sandbox-jobs.json"));
        gens.push(other.set_upload_manifest(provider, sandbox, &set_of(&["y"])));
        assert!(gens.iter().all(|&gen| gen > started_a), "{started_a} vs {gens:?}");
        assert!(gens.windows(2).all(|w| w[0] < w[1]), "{gens:?}");
        // A ends: what was noted since is not its own, so it is kept.
        ledger.note_upload_end(provider, sandbox, &curr_a, started_a);
        assert_eq!(ledger.upload_manifest(provider, sandbox), Some(set_of(&["a", "x"])));
    }

    /// The prune script never reaches out of the work folder through a
    /// link, even one to a sibling folder whose name starts the same and
    /// with `CDPATH` set, in a work folder whose name holds spaces and glob
    /// characters; a link inside it (a broken one too) is removed itself,
    /// what it points to left.
    #[cfg(unix)]
    #[test]
    fn the_prune_script_never_follows_a_link_out_of_the_work_folder() {
        let dir = tempdir::Dir::new("prune-links");
        let work = dir.0.join("w[1]* x");
        let outside = dir.0.join("w[1]* x2");
        std::fs::create_dir_all(outside.join("sub")).unwrap();
        std::fs::write(outside.join("f.txt"), "keep").unwrap();
        std::fs::write(outside.join("sub/g"), "keep").unwrap();
        std::fs::write(outside.join("target.txt"), "keep").unwrap();
        std::fs::create_dir_all(work.join("real/inner")).unwrap();
        std::fs::write(work.join("real/inner/h"), "stale").unwrap();
        std::fs::write(work.join("plain.txt"), "stale").unwrap();
        // A folder the earlier upload held, now a link to the sibling.
        std::os::unix::fs::symlink(&outside, work.join("d")).unwrap();
        std::os::unix::fs::symlink("../w[1]* x2/sub", work.join("rel")).unwrap();
        std::os::unix::fs::symlink(outside.join("target.txt"), work.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("nowhere"), work.join("broken")).unwrap();
        // `CDPATH` naming the sibling's parent, with a `d` there too.
        std::fs::create_dir_all(dir.0.join("d")).unwrap();
        std::fs::write(dir.0.join("d/f.txt"), "keep").unwrap();
        let stale = set_of(&["d/f.txt", "d/sub/g", "rel/g", "link.txt", "broken", "plain.txt", "real/inner/h"]);
        let script = prune_script(&stale, &set_of(&["kept.txt"]));
        let out = std::process::Command::new("sh").arg("-c").arg(&script).env("CDPATH", &dir.0).current_dir(&work).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for kept in [outside.join("f.txt"), outside.join("sub/g"), outside.join("target.txt"), dir.0.join("d/f.txt")] {
            assert!(kept.exists(), "{} was removed: {script}", kept.display());
        }
        assert!(outside.join("sub").is_dir() && outside.is_dir());
        assert!(std::fs::symlink_metadata(work.join("d")).unwrap().file_type().is_symlink(), "the link out is never removed as a folder");
        assert!(std::fs::symlink_metadata(work.join("rel")).unwrap().file_type().is_symlink());
        for gone in ["link.txt", "broken", "plain.txt", "real"] {
            assert!(std::fs::symlink_metadata(work.join(gone)).is_err(), "{gone} stayed: {script}");
        }
    }

    #[cfg(unix)]
    /// Two jobs in one kept sandbox, the second sent its folder and ended
    /// while the first still runs: the first, ending last, never narrows
    /// what was noted to its own folder, so what the second sent is still
    /// pruned by the next folder sent there.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn overlapping_uploads_into_one_kept_sandbox_never_lose_a_file_noted() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("boxes/sb-kept");
        std::fs::create_dir_all(&work).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["a", "b"])));
        assert_eq!(run_seen(&run, no_stop(), Some(&ledger)).await.0.state, JobState::Done);
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&["a", "b"])));
        let one = kept_job(&plugin, "touch started-1; while [ ! -f release-1 ]; do sleep 0.05; done", Some(tgz(&dir.0.join("one.tgz"), &["a", "b", "c"])));
        let two = kept_job(&plugin, "true", Some(tgz(&dir.0.join("two.tgz"), &["a", "b", "d"])));
        let first = run_seen(&one, no_stop(), Some(&ledger));
        let then = async {
            while !work.join("started-1").exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let (end, seen) = run_seen(&two, no_stop(), Some(&ledger)).await;
            assert_eq!(end.state, JobState::Done, "{}", seen.all());
            assert_eq!(ledger.upload_manifest(&two.provider_id, "sb-kept"), Some(set_of(&["a", "b", "d"])));
            std::fs::write(work.join("release-1"), "").unwrap();
        };
        let ((end, seen), ()) = tokio::join!(first, then);
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let noted = ledger.upload_manifest(&one.provider_id, "sb-kept").unwrap();
        assert!(noted.contains("d") && noted.contains("c"), "{noted:?}");
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("c.tgz"), &["a", "b"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: pruning 2 stale file(s)"), "{}", seen.all());
        assert_eq!(tree(&work), ["a", "b", "release-1", "started-1"]);
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), Some(set_of(&["a", "b"])));
    }

    #[cfg(unix)]
    /// A sandbox a job made and keeps, sent no folder, is noted empty: the
    /// first folder sent there is never taken for one from before
    /// manifests, and the next prunes as it should.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_made_kept_and_sent_nothing_is_noted_empty() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let mut run = job_run(&plugin, "true", pill_proto::JobSandbox { keep: true, upload: false, ..pill_proto::JobSandbox::default() });
        run.folder = None;
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        let kept = made.last().unwrap().clone();
        assert_eq!(ledger.upload_manifest(&run.provider_id, &kept), Some(set_of(&[])));
        let named = |command: &str, archive: PathBuf| {
            let mut run = job_run(&plugin, command, pill_proto::JobSandbox { sandbox: Some(kept.clone()), ..pill_proto::JobSandbox::default() });
            run.folder = Some(archive);
            run
        };
        let run = named("true", tgz(&dir.0.join("a.tgz"), &["one", "two"]));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(!seen.text(Stderr).contains("no prior upload manifest") && !seen.text(Stderr).contains("pruning"), "{}", seen.all());
        let run = named("true", tgz(&dir.0.join("b.tgz"), &["one"]));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(seen.text(Stderr).contains("sandbox: pruning 1 stale file(s)") && !seen.text(Stderr).contains("warning"), "{}", seen.all());
        assert_eq!(tree(&dir.0.join("boxes").join(&kept)), ["one"]);
    }

    #[cfg(unix)]
    /// A folder whose file list the hub cannot read, unpacked in a kept
    /// sandbox anyway, lets go of what was noted there and says so.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_the_hub_cannot_list_says_what_was_noted_is_let_go() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["one"])));
        assert_eq!(run_seen(&run, no_stop(), Some(&ledger)).await.0.state, JobState::Done);
        // One file, its end-of-archive blocks left out and a partial block
        // after it: GNU tar drops the partial block and unpacks it whole,
        // the hub's reader refuses it.
        let whole = std::fs::read(tgz(&dir.0.join("b.tgz"), &["two"])).unwrap();
        let mut body = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&whole[..]), &mut body).unwrap();
        body.truncate(512 + 512);
        body.extend_from_slice(&[0u8; 7]);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &body).unwrap();
        let odd = dir.0.join("odd.tgz");
        std::fs::write(&odd, gz.finish().unwrap()).unwrap();
        assert_eq!(archive_files(&odd), None);
        let run = kept_job(&plugin, "cat two", Some(odd));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "two\n");
        assert!(seen.text(Stderr).contains("sandbox: warning: the folder's file list could not be read; the next folder sent into sb-kept cannot prune what this one held\n"), "{}", seen.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, "sb-kept"), None);
    }

    #[cfg(unix)]
    /// Asked to (`remove_folder_after_start`), the hub's archive of the
    /// folder is removed once the command's start is confirmed, while the
    /// command still runs; on a failure before the start it is kept for
    /// the next provider tried; and never removed unless asked.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folders_archive_is_removed_once_its_command_started_and_kept_before() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::write(work.join("src/hello.txt"), "from the folder\n").unwrap();
        let (code, said, err) = pack(&dir.0, Some(&work.to_string_lossy()), &dir.0, &dir.0.join("node"));
        let (_, _, packed) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        // A copy of the archive per case, as the hub spools one per job.
        let spooled = |name: &str| {
            let at = dir.0.join(name);
            std::fs::copy(&packed, &at).unwrap();
            at
        };
        // The command waits (a while at most) for the hub's copy to go, and
        // says whether it went while it ran.
        let waits_for_it = |archive: &Path| format!("i=0; while [ -e '{0}' ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done; if [ -e '{0}' ]; then echo still there; else echo gone while running; fi; cat src/hello.txt", archive.display());
        // Asked: gone while the command runs, the folder unpacked there.
        let archive = spooled("removed.tgz");
        let mut run = job_run(&plugin, &waits_for_it(&archive), pill_proto::JobSandbox::default());
        run.folder = Some(archive.clone());
        run.remove_folder_after_start = true;
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "gone while running\nfrom the folder\n");
        assert!(!archive.exists());
        // Asked, and its sandbox fails before the start: kept for the next.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let archive = spooled("kept.tgz");
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        run.folder = Some(archive.clone());
        run.remove_folder_after_start = true;
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(end.fail_over, "{end:?}");
        assert!(archive.exists(), "kept for the next provider");
        std::fs::remove_file(dir.0.join("stopped")).unwrap();
        // Not asked: left where it is, however the job went.
        let archive = spooled("left.tgz");
        let mut run = job_run(&plugin, "cat src/hello.txt", pill_proto::JobSandbox::default());
        run.folder = Some(archive.clone());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert!(archive.exists(), "never removed unless asked");
    }

    #[cfg(unix)]
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_job_prints_past_one_look_arrives_whole_and_in_order() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let mut run = job_run(&plugin, "i=0; while [ $i -lt 400 ]; do echo \"line $i\"; echo \"warn $i\" >&2; i=$((i+1)); done", pill_proto::JobSandbox::default());
        run.read_most = 777;
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(end.exit_code, Some(0));
        let want: String = (0..400).map(|i| format!("line {i}\n")).collect();
        assert_eq!(seen.text(Stdout), want);
        let warned: String = (0..400).map(|i| format!("warn {i}\n")).collect();
        assert!(seen.text(Stderr).contains(&warned));
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// A provider that cuts what a look gives back (its own output limit):
    /// the looks read smaller pieces until they come back whole, and all
    /// the job printed arrives.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn looks_a_provider_cuts_are_read_again_in_smaller_pieces() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("cut-looks"), "").unwrap();
        let run = job_run(&plugin, "head -c 300000 /dev/zero | tr '\\0' a; echo", pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.text(Stderr));
        assert_eq!(seen.text(Stdout), format!("{}\n", "a".repeat(300_000)));
    }

    #[cfg(unix)]
    /// A provider whose limit only the least look fits: the looks halve
    /// all the way down without the job giving up, for a cut look is no
    /// failed one; cut even at the least, they count, and the job fails in
    /// words.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn halved_looks_reach_the_least_before_cut_looks_count_as_failures() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        // 16 KiB in base64 fits, 32 KiB does not: six halvings from 1 MiB.
        std::fs::write(dir.0.join("cut-looks"), "30000").unwrap();
        let run = job_run(&plugin, "head -c 100000 /dev/zero | tr '\\0' a; echo", pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.text(Stderr));
        assert_eq!(seen.text(Stdout), format!("{}\n", "a".repeat(100_000)));
        // Nothing fits: cut at the least, five times in a row and for long
        // enough, it fails.
        std::fs::write(dir.0.join("cut-looks"), "1000").unwrap();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        let why = end.reason.unwrap_or_default();
        assert!(why.contains("could not be looked at") && why.contains("times in a row") && why.contains("came back cut, read 16 KiB at a time"), "{why}");
    }

    #[cfg(unix)]
    /// Looks lost on their way, more than five in a row but for less time
    /// than a look may fail for, never end a command that runs: they are
    /// asked again, later and for less, and all it printed arrives. Once
    /// looks answer again, they read more each time, back up to the most:
    /// a moment's trouble never slows the rest of the job.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_few_seconds_of_lost_looks_never_end_a_command_that_runs() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("lose-looks"), "6").unwrap();
        // The command runs (a while at most) until the six lost looks and
        // three more were asked, however long this machine takes over them.
        let command = format!("echo before; i=0; while [ $(cat '{}' 2>/dev/null | wc -l) -lt 9 ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done; echo after", dir.0.join("looked").display());
        let run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        // At least a minute at the hub's second, as nothing below would
        // notice it shorter: this run sets its own.
        assert!(run.looks_fail_for() >= run.look_every * 60, "{:?}", run.looks_fail_for());
        // Six slow looks never add up to the time looks may fail for: only
        // how many failed could end it.
        LOOKS_FAIL_WITHIN.lock().unwrap().push((run.job.clone(), Duration::from_secs(600)));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "before\nafter\n");
        let asked = |file: &str| -> Vec<usize> {
            lines(&dir.0.join(file)).iter().map(|l| l.split("head -c ").nth(1).and_then(|n| n.split_whitespace().next()).unwrap().parse().unwrap()).collect()
        };
        let lost = asked("lost");
        assert_eq!(lost.len(), 6, "every lost look was asked again");
        // Each asked for less than the one before.
        assert_eq!(lost[0], READ_MOST);
        assert!(lost.windows(2).all(|w| w[1] == (w[0] / 2).max(READ_LEAST)), "{lost:?}");
        // The looks after them: from half the last lost one, twice as much
        // each time, never past the most.
        let looked = asked("looked");
        assert_eq!(looked[..6], lost[..], "the first six were the lost ones");
        let after = &looked[6..];
        assert!(after.len() >= 3, "{looked:?}");
        assert_eq!(after[0], (lost[5] / 2).max(READ_LEAST), "{looked:?}");
        assert!(after.windows(2).all(|w| w[1] == (w[0] * 2).min(READ_MOST)), "{looked:?}");
        assert!(after.last().copied().unwrap_or_default() > lost[5], "reads grew back: {looked:?}");
    }

    #[cfg(unix)]
    /// Looks lost for good end the job, once they failed both five times
    /// and for long enough, with the plugin's own words, though it said
    /// them at the end of an answer cut short; and the command it started
    /// is ended. Its sandbox was made and the command started, so it
    /// never fails over.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn looks_lost_for_good_fail_the_job_in_the_plugins_own_words() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("lose-looks"), "").unwrap();
        let run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(!end.fail_over, "the command started: it never runs again elsewhere");
        let why = end.reason.unwrap_or_default();
        assert!(why.contains("could not be looked at") && why.contains("times in a row, over"), "{why}");
        assert!(why.ends_with("looking at the command exited 1: the exec ended without an exit code"), "{why}");
        assert!(began.elapsed() >= run.look_every * LOOKS_FAIL_FOR, "failed for long enough first: {:?}", began.elapsed());
        assert!(lines(&dir.0.join("lost")).len() >= LOOKS_FAIL_MOST as usize);
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// `--live` asks the shortest life ([`LIVE_TTL_S`]) of a sandbox whose
    /// plugin's `create` takes `ttl`, and none of one whose does not (or
    /// whose `describe` fails), as `create` would refuse an option it does
    /// not take.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn live_asks_the_shortest_life_only_of_a_plugin_whose_create_takes_a_ttl() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("fail-create"), "").unwrap();
        let checks = lifecycle(&plugin, &[]).await;
        assert_eq!((checks.len(), checks[0].name.as_str(), checks[0].ok), (1, "create", false), "{checks:?}");
        std::fs::write(dir.0.join("no-options"), "").unwrap();
        lifecycle(&plugin, &[]).await;
        assert_eq!(lines(&dir.0.join("created-args")), ["--image default --thread pill-conformance --ttl 600", "--image default --thread pill-conformance"]);
        // A `describe` that fails: no `--ttl` either.
        let broken = "#!/bin/sh\nhere=$(dirname \"$0\")\ncase \"$1\" in\ncreate) shift; echo \"$*\" >> \"$here/created-args\"; echo '{\"error\":{\"code\":\"quota\"}}'; exit 1 ;;\n*) echo nope; exit 1 ;;\nesac\n";
        let (dir, plugin) = script("pill-sandbox-broken", broken);
        lifecycle(&plugin, &[]).await;
        assert_eq!(lines(&dir.0.join("created-args")), ["--image default --thread pill-conformance"]);
    }

    #[cfg(unix)]
    /// A halt while the very first look still hangs, before any look ever
    /// answered, is no proof the command ran: like a halt while looks fail,
    /// it never clears its provider's breaker. Once a look answered, a halt
    /// does.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_halt_before_any_look_answered_never_clears_the_breaker() {
        async fn halted_after(dir: &Path, plugin: &Path, looks: usize) -> (Reached, JobEnd) {
            let id = format!("sb-halted-{looks}");
            std::fs::create_dir_all(dir.join("boxes").join(&id)).unwrap();
            let _ = std::fs::remove_file(dir.join("looked"));
            let run = job_run(plugin, "sleep 30", pill_proto::JobSandbox::default());
            let (stopping, stop) = tokio::sync::watch::channel(false);
            let looked = dir.join("looked");
            let stopper = tokio::spawn(async move {
                while lines(&looked).len() < looks {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let _ = stopping.send(true);
                stopping
            });
            let until = tokio::time::Instant::now() + Duration::from_secs(60);
            let got = run_in_reached(&run, id, true, until, &|_, _| {}, stop, None).await;
            drop(stopper.await);
            got
        }
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("hang-looks"), "").unwrap();
        let (reached, end) = halted_after(&dir.0, &plugin, 1).await;
        assert_eq!(end.state, JobState::Stopped, "{end:?}");
        assert_eq!(reached, Reached::Neither, "stopped while the first look hung: {end:?}");
        assert_eq!(lines(&dir.0.join("looked")).len(), 1, "halted during the first look");
        // The same halt once a look answered: the command ran.
        std::fs::remove_file(dir.0.join("hang-looks")).unwrap();
        let (reached, end) = halted_after(&dir.0, &plugin, 2).await;
        assert_eq!(reached, Reached::Started, "stopped once a look answered: {end:?}");
    }

    /// What boat.dev's plugin says when it refuses a command to a sandbox
    /// it is updating.
    const UPDATING_REFUSAL: &str = r#"{"error":{"code":"sandbox_not_ready","message":"boat.dev answered 409 (sandbox_not_ready): Sandbox is not ready (state: updating)"}}"#;

    fn not_ready_notices(seen: &Seen) -> usize {
        seen.text(Stderr).matches("to be ready again").count()
    }

    #[test]
    fn not_ready_refusals_are_told_apart() {
        for code in ["sandbox_not_ready", "boat_starting", "sandbox_starting", "sandbox_restoring", "sandbox_resuming", "sandbox_securing", "machine_not_running"] {
            assert!(is_not_ready_code(code), "{code}");
        }
        for code in ["agent_lost", "not_found", "network", "sandbox_running_stop_first", ""] {
            assert!(!is_not_ready_code(code), "{code}");
        }
        for (code, message) in [
            ("boat_starting", "Sandbox is starting; retry shortly"),
            ("sandbox_starting", ""),
            ("sandbox_restoring", "x"),
            ("sandbox_resuming", ""),
            ("sandbox_securing", ""),
            ("sandbox_not_ready", "Sandbox is not ready (state: updating)"),
            ("sandbox_not_ready", "boat.dev answered 409 (sandbox_not_ready): still provisioning"),
            ("sandbox_not_ready", "Sandbox is not ready (state: Resuming)"),
            ("sandbox_not_ready", "(state: init)"),
            ("sandbox_not_ready", "cloning its disk"),
        ] {
            assert!(is_transient_not_ready(code, message), "{code}: {message}");
        }
        for (code, message) in [
            ("sandbox_not_ready", "Sandbox is not ready (state: archived)"),
            ("sandbox_not_ready", "Sandbox is not ready (state: error)"),
            ("sandbox_not_ready", "Sandbox sbx_1 is in error: updating failed"),
            ("sandbox_not_ready", "not ready"),
            // A word that only holds a passing state's is not it.
            ("sandbox_not_ready", "initializing the kernel"),
            ("machine_not_running", "updating"),
            ("agent_lost", "updating"),
        ] {
            assert!(!is_transient_not_ready(code, message), "{code}: {message}");
        }
        // The code a plugin said, in its answer or at the end of output cut short.
        let called = |out: Value, stdout: &str| Called { code: Some(1), out, stdout: stdout.into(), stderr: String::new(), leaked: false };
        assert_eq!(plugin_error_code(&called(serde_json::from_str(UPDATING_REFUSAL).unwrap(), UPDATING_REFUSAL)).as_deref(), Some("sandbox_not_ready"));
        assert_eq!(plugin_error_code(&called(Value::Null, &format!("partial out{UPDATING_REFUSAL}"))).as_deref(), Some("sandbox_not_ready"));
        assert_eq!(plugin_error_code(&called(json!({ "error": { "code": " " } }), "")), None);
        assert_eq!(plugin_error_code(&called(Value::Null, "no error here")), None);
        // One lookup for both: the message where said, else the code.
        let coded_only = called(json!({ "error": { "code": "boat_starting" } }), "");
        assert_eq!((plugin_said(&coded_only).as_deref(), plugin_error_code(&coded_only).as_deref()), (Some("boat_starting"), Some("boat_starting")));
        // An error that says neither is no error: the end of the output is read instead.
        let empty = called(json!({ "error": {} }), &format!("cut{UPDATING_REFUSAL}"));
        assert_eq!(plugin_error_code(&empty).as_deref(), Some("sandbox_not_ready"));
        assert!(plugin_said(&empty).unwrap().ends_with("(state: updating)"));
    }

    #[cfg(unix)]
    /// A sandbox its provider takes back mid-run (boat.dev updating it:
    /// `409 sandbox_not_ready`, its status `starting`) for longer than a
    /// look may fail for is waited for, said once, and looked at again once
    /// it runs: the command it ran ends as it did, all it printed intact.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_updated_mid_run_is_waited_for_and_its_command_read_on() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
        std::fs::write(dir.0.join("status-says"), "starting").unwrap();
        let mut run = job_run(&plugin, "echo before; sleep 1; echo after", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let fail_for = run.look_every * LOOKS_FAIL_FOR;
        let updated = dir.0.clone();
        let done = tokio::spawn(async move {
            // Until a look was refused, then for longer than a look may fail for.
            until_true(|| updated.join("refused").exists()).await;
            tokio::time::sleep(fail_for * 2).await;
            std::fs::remove_file(updated.join("not-ready")).unwrap();
            std::fs::remove_file(updated.join("status-says")).unwrap();
        });
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        done.await.unwrap();
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(end.exit_code, Some(0), "{}", seen.all());
        assert_eq!(seen.text(Stdout), "before\nafter\n");
        assert_eq!(not_ready_notices(&seen), 1, "{}", seen.text(Stderr));
        assert!(began.elapsed() >= fail_for * 2, "waited past a look's failing time: {:?}", began.elapsed());
        // Waited for on its status, never by looks refused again meanwhile.
        assert_eq!(lines(&dir.0.join("refused")).len(), 1);
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    /// The longest [`until_true`] waits: a test whose condition never
    /// holds fails, never hangs.
    const UNTIL_TRUE_MOST: Duration = Duration::from_secs(10);

    /// Waits on until `done` holds, a few ms apart; panics past
    /// [`UNTIL_TRUE_MOST`].
    async fn until_true(mut done: impl FnMut() -> bool) {
        let began = std::time::Instant::now();
        while !done() {
            assert!(began.elapsed() < UNTIL_TRUE_MOST, "until_true: the condition did not hold within {UNTIL_TRUE_MOST:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[cfg(unix)]
    /// A halt on the first look after its status said `running` again,
    /// before any look answered since the sandbox was not ready, is no
    /// proof the command still runs: no look failed in a row by then
    /// (`fails` is 0, and a look answered before), but the wait is not
    /// over (`not_ready_since`), so it never clears its provider's breaker.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_halt_on_the_first_look_after_a_status_recovery_never_clears_the_breaker() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let id = "sb-recovered".to_owned();
        std::fs::create_dir_all(dir.0.join("boxes").join(&id)).unwrap();
        let mut run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let (stopping, stop) = tokio::sync::watch::channel(false);
        let here = dir.0.clone();
        let stopper = tokio::spawn(async move {
            // A look answered (a second began once the first had).
            until_true(|| lines(&here.join("looked")).len() >= 2).await;
            // Then refused as updating: its status is asked while it starts.
            std::fs::write(here.join("status-says"), "starting").unwrap();
            std::fs::write(here.join("not-ready"), UPDATING_REFUSAL).unwrap();
            until_true(|| lines(&here.join("said-states")).iter().any(|s| s == "starting")).await;
            // Running again; the next look hangs, and is halted.
            let looked = lines(&here.join("looked")).len();
            std::fs::write(here.join("hang-looks"), "").unwrap();
            std::fs::write(here.join("status-says"), "running").unwrap();
            until_true(|| lines(&here.join("said-states")).iter().any(|s| s == "running") && lines(&here.join("looked")).len() > looked).await;
            let _ = stopping.send(true);
            stopping
        });
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let (reached, end) = run_in_reached(&run, id, true, until, &|_, _| {}, stop, None).await;
        drop(stopper.await.unwrap());
        assert_eq!(end.state, JobState::Stopped, "{end:?}");
        assert_eq!(reached, Reached::Neither, "halted before a look answered again: {end:?}");
        assert_eq!(lines(&dir.0.join("refused")).len(), 1, "refused once, then waited on its status");
    }

    #[cfg(unix)]
    /// Its status not answered for a while as it waits (a provider's own
    /// moment's trouble) never ends the wait, nor sends looks again: it is
    /// asked again until the sandbox runs.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_status_not_answered_while_waiting_is_asked_again() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
        std::fs::write(dir.0.join("status-says"), "starting").unwrap();
        let mut run = job_run(&plugin, "echo before; sleep 1; echo after", pill_proto::JobSandbox::default());
        // Wide enough that a loaded machine's slow process spawns never
        // stretch the whole wait past its not-ready bound (NOT_READY_FOR
        // looks: 7.5 s here, not 3 s at 10 ms).
        run.look_every = Duration::from_millis(25);
        let fail_for = run.look_every * LOOKS_FAIL_FOR;
        let here = dir.0.clone();
        let done = tokio::spawn(async move {
            let errors = || lines(&here.join("said-states")).iter().filter(|s| *s == "error").count();
            // Waiting on its status (the probe and one more), then not answered.
            until_true(|| lines(&here.join("said-states")).len() >= 2).await;
            std::fs::write(here.join("status-says"), "error").unwrap();
            // From the first ask it saw unanswered: at least a look's failing
            // time unanswered, over at least three asks, not that on top.
            until_true(|| errors() >= 1).await;
            let errored = std::time::Instant::now();
            until_true(|| errors() >= 3).await;
            tokio::time::sleep(fail_for.saturating_sub(errored.elapsed())).await;
            // And asked unanswered once more past it, so the wait itself saw
            // its status unanswered for all of that time.
            let asked = errors();
            until_true(|| errors() > asked).await;
            std::fs::remove_file(here.join("not-ready")).unwrap();
            std::fs::remove_file(here.join("status-says")).unwrap();
        });
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        // Ended early (a failure): the helper may wait on a state never reached.
        if end.state == JobState::Done {
            done.await.unwrap();
        } else {
            done.abort();
        }
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "before\nafter\n");
        assert_eq!(not_ready_notices(&seen), 1, "{}", seen.text(Stderr));
        assert!(lines(&dir.0.join("said-states")).iter().filter(|s| *s == "error").count() >= 3);
        assert_eq!(lines(&dir.0.join("refused")).len(), 1, "waited on its status throughout");
    }

    #[cfg(unix)]
    /// A status that turns `running` and `starting` in turn while every
    /// look is still refused never makes the wait start over: it is
    /// bounded by when the sandbox was first not ready, said once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_status_flapping_while_looks_are_refused_is_waited_for_a_bounded_while() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
        std::fs::write(dir.0.join("status-says"), "flap").unwrap();
        let mut run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let not_ready_for = run.look_every * NOT_READY_FOR;
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(!end.fail_over);
        let why = end.reason.unwrap_or_default();
        assert!(why.starts_with("the sandbox stayed not ready for ") && why.ends_with("(state: updating)"), "{why}");
        assert!(began.elapsed() >= not_ready_for, "{:?}", began.elapsed());
        assert!(began.elapsed() < not_ready_for * 4, "bounded: {:?}", began.elapsed());
        assert_eq!(not_ready_notices(&seen), 1, "{}", seen.text(Stderr));
        // Many turns: each `running` sent a look again, refused again.
        let said = lines(&dir.0.join("said-states"));
        assert!(said.iter().filter(|s| *s == "running").count() >= 3 && lines(&dir.0.join("refused")).len() >= 3, "{said:?}");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// The note that the job waits starts a line of its own, never glued
    /// to a line of the command's stderr not yet ended.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_waiting_note_never_joins_a_line_the_command_was_printing() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let mut run = job_run(&plugin, "printf partial >&2; sleep 2; echo after", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let seen = Seen::default();
        let into = seen.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
        let here = dir.0.clone();
        let watched = seen.clone();
        let updated = async move {
            // Once its partial line is shown: not ready, until the note is.
            until_true(|| watched.text(Stderr).contains("partial")).await;
            std::fs::write(here.join("status-says"), "starting").unwrap();
            std::fs::write(here.join("not-ready"), UPDATING_REFUSAL).unwrap();
            until_true(|| not_ready_notices(&watched) > 0).await;
            std::fs::remove_file(here.join("not-ready")).unwrap();
            std::fs::remove_file(here.join("status-says")).unwrap();
        };
        let (end, ()) = tokio::join!(run_job(&run, &printed, no_stop(), None), updated);
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "after\n");
        let err = seen.text(Stderr);
        assert!(err.contains("partial\nsandbox: waiting for ") && err.contains(" to be ready again\n"), "{err:?}");
        assert_eq!(not_ready_notices(&seen), 1, "{err:?}");
    }

    #[cfg(unix)]
    /// One that stays not ready past [`NOT_READY_FOR`] ends the job, in
    /// bounded time, saying why; its sandbox is destroyed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_never_ready_again_ends_the_job_in_bounded_time() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
        std::fs::write(dir.0.join("status-says"), "starting").unwrap();
        let mut run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let not_ready_for = run.look_every * NOT_READY_FOR;
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(!end.fail_over, "the command started: it never runs again elsewhere");
        let why = end.reason.unwrap_or_default();
        assert!(why.starts_with("the sandbox stayed not ready for ") && why.ends_with("while the command ran: looking at the command exited 1: boat.dev answered 409 (sandbox_not_ready): Sandbox is not ready (state: updating)"), "{why}");
        assert!(began.elapsed() >= not_ready_for, "waited for it first: {:?}", began.elapsed());
        assert!(began.elapsed() < not_ready_for * 4, "bounded: {:?}", began.elapsed());
        assert_eq!(not_ready_notices(&seen), 1, "{}", seen.text(Stderr));
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// A status that reads `running` while every look is refused as not
    /// ready (boat.dev's control plane ahead of its worker) is waited past
    /// a look's failing time, but never for ever.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_status_over_refused_looks_is_waited_for_a_bounded_while() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
        let mut run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        run.look_every = Duration::from_millis(10);
        let (fail_for, not_ready_for) = (run.look_every * LOOKS_FAIL_FOR, run.look_every * NOT_READY_FOR);
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(!end.fail_over);
        let why = end.reason.unwrap_or_default();
        assert!(why.starts_with("the sandbox stayed not ready for ") && why.contains("(state: updating)"), "{why}");
        assert!(began.elapsed() >= not_ready_for && not_ready_for > fail_for, "waited past a look's failing time: {:?}", began.elapsed());
        assert!(began.elapsed() < not_ready_for * 4, "bounded: {:?}", began.elapsed());
        assert_eq!(not_ready_notices(&seen), 1, "{}", seen.text(Stderr));
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// Refused as not ready by a sandbox its status says is stopped or
    /// gone: the job ends at once, never after five looks or a minute.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once() {
        for (state, said) in [("stopped", "the sandbox stopped while the command ran: "), ("not_found", "the sandbox disappeared while the command ran: ")] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            std::fs::write(dir.0.join("not-ready"), UPDATING_REFUSAL).unwrap();
            std::fs::write(dir.0.join("status-says"), state).unwrap();
            let run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
            let began = std::time::Instant::now();
            let (end, seen) = run_seen(&run, no_stop(), None).await;
            assert_eq!(end.state, JobState::Failed, "{state}: {}", seen.all());
            assert!(!end.fail_over, "{state}");
            let why = end.reason.unwrap_or_default();
            assert!(why.starts_with(said) && why.ends_with("(state: updating)"), "{state}: {why}");
            assert_eq!(lines(&dir.0.join("refused")).len(), 1, "{state}: one look, never five");
            assert!(began.elapsed() < run.look_every * LOOKS_FAIL_FOR, "{state}: {:?}", began.elapsed());
            assert_eq!(not_ready_notices(&seen), 0, "{state}");
        }
    }

    /// How far a job got, as its provider's breaker counts it, for every
    /// phase, made or given, and way it came: only a command that ran clears
    /// the breaker (exited, or stopped or out of time once it ran and while
    /// its looks answered); only a sandbox made for it failing before its
    /// start was asked counts against the provider; a start asked but never
    /// confirmed, a halt while its looks failed, an unpack failure, a command
    /// lost or gone, or an unread folder is neither. A pull that failed once
    /// its command ran (the hub unable to keep what it brings back among
    /// them) still clears it.
    #[test]
    fn only_a_command_that_ran_clears_the_breaker_and_only_a_made_sandbox_failing_before_its_start_counts() {
        use StartPhase::*;
        let failed = || Came::failed("it broke".into());
        let unsent = || Came::Unsent("the archive could not be read".into());
        let pull_failed = || Came::PullFailed("the hub could not keep what it brings back".into());
        let cases: Vec<(StartPhase, bool, Came, Reached, &str)> = vec![
            // Before its start was asked.
            (BeforeStart, true, failed(), Reached::SandboxFailed, "a sandbox made for it failing before the start"),
            (BeforeStart, false, failed(), Reached::Neither, "a sandbox it was given failing before the start"),
            (BeforeStart, true, Came::Halted(Halt::Stopped), Reached::Neither, "stopped before the start"),
            (BeforeStart, true, Came::Halted(Halt::TimedOut), Reached::Neither, "out of time before the start"),
            (BeforeStart, false, Came::Halted(Halt::Stopped), Reached::Neither, "stopped before the start, given"),
            (BeforeStart, true, unsent(), Reached::Neither, "its folder not read here"),
            (BeforeStart, false, unsent(), Reached::Neither, "its folder not read here, given"),
            (BeforeStart, true, pull_failed(), Reached::Neither, "a pull failed before the start"),
            // Its start asked, never confirmed.
            (StartAsked, true, failed(), Reached::Neither, "a start asked and refused"),
            (StartAsked, false, failed(), Reached::Neither, "a start asked and refused, given"),
            (StartAsked, true, Came::Halted(Halt::Stopped), Reached::Neither, "stopped while its start was asked"),
            (StartAsked, true, Came::Halted(Halt::TimedOut), Reached::Neither, "out of time while its start was asked"),
            (StartAsked, true, pull_failed(), Reached::Neither, "a pull failed while its start was asked"),
            // It ran.
            (Running, true, Came::Exited(0, None), Reached::Started, "ran and exited 0"),
            (Running, true, Came::Exited(3, None), Reached::Started, "ran and exited 3"),
            (Running, true, Came::Exited(101, Some("a process ran out of memory".into())), Reached::Started, "ran and exited 101, out of memory"),
            (Running, false, Came::Exited(1, None), Reached::Started, "ran and exited 1, given"),
            (Running, true, Came::Halted(Halt::Stopped), Reached::Started, "stopped once it ran"),
            (Running, true, Came::Halted(Halt::TimedOut), Reached::Started, "out of time once it ran"),
            (Running, true, failed(), Reached::Neither, "lost or gone once it ran"),
            (Running, false, failed(), Reached::Neither, "lost or gone once it ran, given"),
            (Running, true, Came::NotUnpacked, Reached::Neither, "its folder not unpacked there"),
            (Running, false, Came::NotUnpacked, Reached::Neither, "its folder not unpacked there, given"),
            (Running, true, pull_failed(), Reached::Started, "ran, and its pull failed (the hub could not keep it)"),
            (Running, false, pull_failed(), Reached::Started, "ran, and its pull failed, given"),
            // It ran, but its last looks failed.
            (LooksFailing, true, Came::Halted(Halt::Stopped), Reached::Neither, "stopped while its looks failed"),
            (LooksFailing, false, Came::Halted(Halt::Stopped), Reached::Neither, "stopped while its looks failed, given"),
            (LooksFailing, true, Came::Halted(Halt::TimedOut), Reached::Neither, "out of time while its looks failed"),
            (LooksFailing, false, Came::Halted(Halt::TimedOut), Reached::Neither, "out of time while its looks failed, given"),
            (LooksFailing, true, failed(), Reached::Neither, "failing while its looks failed"),
            (LooksFailing, false, failed(), Reached::Neither, "failing while its looks failed, given"),
            (LooksFailing, true, pull_failed(), Reached::Neither, "a pull failed while its looks failed"),
        ];
        for (phase, made, came, want, what) in cases {
            assert_eq!(classify_reached(phase, made, &came), want, "{what}: {phase:?}, made {made}");
        }
    }

    #[cfg(unix)]
    /// A sandbox named for a job and found stopped is woken first where its
    /// provider wakes one (`resume`), once; where it does not, the job fails
    /// saying so, as before.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_named_sandbox_found_stopped_is_woken_where_its_provider_can() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(&plugin, "echo ran", named);
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.reason.as_deref(), Some("the sandbox is stopped"), "no `resume`: {end:?}");
        assert!(lines(&dir.0.join("resumed")).is_empty());
        run.resumes = true;
        let into = Seen::default();
        let kept = into.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| kept.0.lock().unwrap().push((stream, text));
        let end = run_in(&run, "sb-kept".into(), false, until, &printed, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}: {}", into.all());
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept"]);
        assert!(into.text(Stdout).contains("ran") && into.text(Stderr).contains("is stopped; waking it"), "{}", into.all());
        let woke = into.text(Stderr);
        assert!(woke.contains("/tmp") && woke.contains("~/.cache"), "the wake line names what may reset: {woke}");
    }

    /// The time to live a job's sandbox is made with is the one a sandbox
    /// it reuses has its auto-stop moved to: `ttl_s` as asked, else its
    /// timeout, a margin and a pull's time.
    #[test]
    fn a_jobs_desired_time_to_live_is_what_create_is_given() {
        let ttl_of = |run: &JobRun| {
            let args = run.create_args().unwrap();
            args[args.iter().position(|a| a == "--ttl").unwrap() + 1].parse::<u32>().unwrap()
        };
        let mut run = job_run(Path::new("/opt/mock/pill-sandbox-mock"), "true", pill_proto::JobSandbox { timeout_s: Some(600), ..pill_proto::JobSandbox::default() });
        run.create = vec!["ttl".into()];
        assert_eq!((run.desired_ttl_s(), ttl_of(&run)), (600 + TTL_MARGIN_S, 600 + TTL_MARGIN_S));
        run.asked.pull = Some(pill_proto::sandbox_jobs::JobPull { paths: vec!["out".into()], to: None });
        let pulled = 600 + TTL_MARGIN_S + pill_proto::sandbox_jobs::SANDBOX_PULL_MOST_S;
        assert_eq!((run.desired_ttl_s(), ttl_of(&run)), (pulled, pulled));
        run.asked.ttl_s = Some(7_200);
        assert_eq!((run.desired_ttl_s(), ttl_of(&run)), (7_200, 7_200));
    }

    #[cfg(unix)]
    /// A kept sandbox a job reuses while it runs has its auto-stop moved to
    /// the job's time before the job starts, by a `resume` told it
    /// (`PILL_SANDBOX_TTL_S`), where its provider takes a time to live:
    /// once, or twice when the first answered `starting`, never more; a
    /// `resume` that fails never fails the job, and is never asked again.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reused_running_sandbox_has_its_auto_stop_moved_before_its_job() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        std::fs::write(dir.0.join("resume-says"), "running").unwrap();
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), timeout_s: Some(600), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(&plugin, "echo ran", named);
        run.resumes = true;
        run.create = vec!["ttl".into()];
        let want = run.desired_ttl_s().to_string();
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}");
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept"], "asked once");
        assert_eq!(lines(&dir.0.join("resumed-ttl")), [want.as_str()]);
        // Answered `starting` (waking after all): waited for, then asked
        // once more once it runs, which answers `running`.
        std::fs::remove_file(dir.0.join("resume-says")).unwrap();
        std::fs::write(dir.0.join("resume-then"), "running").unwrap();
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}");
        assert_eq!(lines(&dir.0.join("resumed")).len(), 3, "starting, then running");
        assert_eq!(lines(&dir.0.join("resumed-ttl")), [want.as_str(), want.as_str(), want.as_str()]);
        // Answering `starting` every time: asked twice, never more.
        std::fs::remove_file(dir.0.join("resume-says")).unwrap();
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}");
        assert_eq!(lines(&dir.0.join("resumed")).len(), 5, "capped at two");
        // Refused: the sandbox runs, and so does the job.
        std::fs::write(dir.0.join("fail-resume"), "").unwrap();
        let into = Seen::default();
        let kept = into.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| kept.0.lock().unwrap().push((stream, text));
        let end = run_in(&run, "sb-kept".into(), false, until, &printed, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}: {}", into.all());
        assert!(into.text(Stdout).contains("ran"), "{}", into.all());
        assert_eq!(lines(&dir.0.join("resumed")).len(), 6, "a failed keep-alive is asked once");
        std::fs::remove_file(dir.0.join("fail-resume")).unwrap();
        // Its own `ttl_s`, as asked.
        run.asked.ttl_s = Some(7_200);
        assert_eq!(run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await.state, JobState::Done);
        assert_eq!(lines(&dir.0.join("resumed-ttl")).last().map(String::as_str), Some("7200"));
        // A provider that takes no time to live, or wakes none, is asked nothing.
        let before = lines(&dir.0.join("resumed")).len();
        run.create = Vec::new();
        assert_eq!(run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await.state, JobState::Done);
        run.create = vec!["ttl".into()];
        run.resumes = false;
        assert_eq!(run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await.state, JobState::Done);
        assert_eq!(lines(&dir.0.join("resumed")).len(), before);
    }

    #[cfg(unix)]
    /// A kept sandbox a job finds stopped is woken told the job's time
    /// (`PILL_SANDBOX_TTL_S`): once when the wake answers `running`, and
    /// once more, when it runs, when the wake answered `starting`.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reused_stopped_sandbox_is_woken_with_its_jobs_time() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), timeout_s: Some(600), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(&plugin, "echo woke", named);
        run.resumes = true;
        run.create = vec!["ttl".into()];
        let want = run.desired_ttl_s().to_string();
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        // Woken running: moved as it woke, never asked again.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        std::fs::write(dir.0.join("resume-says"), "running").unwrap();
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}");
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept"]);
        assert_eq!(lines(&dir.0.join("resumed-ttl")), [want.as_str()]);
        // Woken `starting`, then running: asked once more once it runs,
        // which answers `running`.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        std::fs::remove_file(dir.0.join("resume-says")).unwrap();
        std::fs::write(dir.0.join("resume-then"), "running").unwrap();
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}");
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept", "sb-kept", "sb-kept"]);
        assert_eq!(lines(&dir.0.join("resumed-ttl")), [want.as_str(), want.as_str(), want.as_str()]);
        // A provider that takes no time to live is woken told none.
        std::fs::remove_file(dir.0.join("resume-says")).unwrap();
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        run.create = Vec::new();
        assert_eq!(run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await.state, JobState::Done);
        assert_eq!(lines(&dir.0.join("resumed-ttl")).last().map(String::as_str), Some("-"));
        assert_eq!(lines(&dir.0.join("resumed")).len(), 4, "woken once, no keep-alive");
    }

    #[cfg(unix)]
    /// A sandbox woken for a job may still say it is stopped for a poll or
    /// two while it wakes: waited for, never failed on at once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_woken_sandbox_still_said_stopped_while_it_wakes_is_waited_for() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        std::fs::write(dir.0.join("wake-slow"), "2").unwrap();
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(&plugin, "echo woke", named);
        run.resumes = true;
        let into = Seen::default();
        let kept = into.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| kept.0.lock().unwrap().push((stream, text));
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let end = run_in(&run, "sb-kept".into(), false, until, &printed, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?}: {}", into.all());
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept"], "woken once");
        assert!(!dir.0.join("waking").exists(), "its stopped polls were read through");
        assert!(into.text(Stdout).contains("woke"), "{}", into.all());
    }

    #[cfg(unix)]
    /// A woken sandbox still said stopped once its time to run is out
    /// fails as a wake that never came (transient), never as one no one
    /// woke.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_woken_sandbox_still_stopped_past_its_time_fails_as_a_wake_timeout() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        std::fs::write(dir.0.join("wake-slow"), "1000000").unwrap();
        let named = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(&plugin, "echo woke", named);
        (run.resumes, run.look_every, run.running_within) = (true, Duration::from_millis(10), Duration::from_secs(1));
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let began = std::time::Instant::now();
        let end = run_in(&run, "sb-kept".into(), false, until, &|_, _| {}, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{end:?}");
        assert_eq!(end.reason.as_deref(), Some("the sandbox was woken but did not reach running within 1 s"), "{end:?}");
        assert!(!end.fail_over && !end.retry_fresh, "a named sandbox never fails over: {end:?}");
        assert_eq!(lines(&dir.0.join("resumed")), ["sb-kept"], "woken once");
        assert!(began.elapsed() < Duration::from_secs(30), "never the real 300 s: {:?}", began.elapsed());
    }

    #[cfg(unix)]
    /// A sandbox made for a job that fails it before its command starts
    /// may hand the job to another provider, one it was to keep too; one
    /// named never.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_job_never_started_in_a_sandbox_made_for_it_may_fail_over() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        // The provider's fault (its sandbox never runs) before the start.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert_eq!(end.reason.as_deref(), Some("the sandbox is stopped"));
        assert!(end.fail_over, "nothing ran: {end:?}");
        assert!(!seen.text(Stdout).contains("never"));
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")), "its sandbox is gone first");
        // To be kept, and broken before its start: destroyed, as it is not
        // worth keeping, and left for another the same.
        run.asked = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        let (end, _) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed);
        assert!(end.fail_over && !end.retry_fresh, "nothing ran, and it was refused, not unanswered: {end:?}");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")), "a kept sandbox broken before its start is destroyed too");
        // Named: one the member gave it.
        let made = lines(&dir.0.join("made"));
        run.asked = pill_proto::JobSandbox { sandbox: Some(made[0].clone()), ..pill_proto::JobSandbox::default() };
        std::fs::create_dir_all(dir.0.join("boxes").join(&made[0])).unwrap();
        let (end, _) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed);
        assert!(!end.fail_over, "{end:?}");
        // The hub's own fault: the archive it sends every provider cannot
        // be read, so no other is tried, though nothing ran.
        std::fs::remove_file(dir.0.join("stopped")).unwrap();
        run.asked = pill_proto::JobSandbox::default();
        run.folder = Some(dir.0.join("no-such-archive.tgz"));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(end.reason.clone().unwrap_or_default().contains("the folder's archive could not be read"), "{:?}", end.reason);
        assert!(!end.fail_over, "{end:?}");
    }

    /// A step's failure says the plugin's own error, also where it came at
    /// the end of output cut short (no JSON as a whole), redacted; else its
    /// stderr; else how much it printed: never an exit code alone.
    #[test]
    fn a_failed_step_says_the_plugins_own_words_wherever_it_put_them() {
        let called = |code: i32, stdout: &str, stderr: &str| {
            let out = stdout.lines().rev().map(str::trim).find(|l| !l.is_empty()).and_then(|l| serde_json::from_str::<Value>(l).ok()).unwrap_or(Value::Null);
            Called { code: Some(code), out, stdout: stdout.into(), stderr: stderr.into(), leaked: false }
        };
        let hidden = [SECRET];
        let glued = called(1, "{\"done\":false,\"out\":\"QUJ{\"error\":{\"code\":\"agent_lost\",\"message\":\"the exec ended without an exit code\"}}\n", "");
        assert_eq!(said("looking at the command", &glued, &hidden), "looking at the command exited 1: the exec ended without an exit code");
        let answer = called(1, "{\"error\":{\"code\":\"unavailable\",\"message\":\"home-sandboxd at 10.0.0.1 is unreachable\"}}\n", "noise");
        assert_eq!(said("looking at the command", &answer, &hidden), "looking at the command exited 1: home-sandboxd at 10.0.0.1 is unreachable");
        let code_only = called(1, "partial{\"error\":{\"code\":\"exec_failed\"}}\n", "");
        assert_eq!(said("looking at the command", &code_only, &hidden), "looking at the command exited 1: exec_failed");
        let secret = called(1, &format!("cut{{\"error\":{{\"code\":\"x\",\"message\":\"bad key {SECRET}\"}}}}\n"), "");
        let words = said("looking at the command", &secret, &hidden);
        assert!(!words.contains(SECRET) && words.contains("bad key"), "{words}");
        // Written another way in JSON (`\u…`), in the tail no answer's
        // scrub reaches: decoded, and redacted all the same.
        let escaped: String = SECRET.chars().map(|c| format!("\\u{:04x}", c as u32)).collect();
        let secret = called(1, &format!("cut{{\"error\":{{\"code\":\"x\",\"message\":\"bad key {escaped}\"}}}}\n"), "");
        assert!(!secret.stdout.contains(SECRET), "escaped in what it printed");
        assert_eq!(said("looking at the command", &secret, &hidden), format!("looking at the command exited 1: bad key {REDACTED}"));
        assert_eq!(said("looking at the command", &called(1, "", "  "), &hidden), "looking at the command exited 1 and printed nothing");
        assert_eq!(said("looking at the command", &called(1, "{\"done\":false,\"out\":\"QU", ""), &hidden), "looking at the command exited 1 and said no more (23 bytes of output, no error)");
        assert_eq!(said("looking at the command", &called(1, "", "sh: 1: oops"), &hidden), "looking at the command exited 1: sh: 1: oops");
    }

    /// The unpack has GNU tar keep quiet about a Mac's extended header
    /// keywords, and any other tar unpack as it is.
    #[test]
    fn the_unpack_keeps_gnu_tar_quiet_about_a_macs_header_keywords() {
        let line = unpack_first("/tmp/pill-job-x", "/tmp/pill-job-x.b64", None);
        assert!(line.contains("tar --warning=no-unknown-keyword --version > /dev/null 2>&1 && _pill_tar_w=--warning=no-unknown-keyword;"), "{line}");
        assert!(line.contains("| tar $_pill_tar_w -xozf - 2> '/tmp/pill-job-x/unpack-said' || _pill_tar_ok=;"), "{line}");
        assert!(line.contains("if [ -s '/tmp/pill-job-x/unpack-said' ]; then if command -v grep > /dev/null 2>&1; then grep -v 'Ignoring unknown extended header keyword' '/tmp/pill-job-x/unpack-said' >&2; else cat '/tmp/pill-job-x/unpack-said' >&2; fi; fi; rm -f '/tmp/pill-job-x/unpack-said';"), "{line}");
        assert!(line.contains("unset _pill_tar_w _pill_tar_ok _pill_b64;"), "{line}");
        // Run: the folder arrives, and the command sees nothing of the unpack.
        let dir = tempdir::Dir::new("unpack-quiet");
        let src = dir.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "x").unwrap();
        let tgz = dir.0.join("a.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).arg("a.txt").status().unwrap().success());
        let (out, sent, job) = unpacked_by_a_job(&dir.0, &std::fs::read(&tgz).unwrap(), "cat a.txt; echo \"[${_pill_tar_w-unset}${_pill_tar_ok-unset}]\"");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "x[unsetunset]\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");
        assert!(!sent.exists(), "what was sent is dropped");
        assert!(!job.join(UNPACK_SAID).exists() && !job.join(UNPACK_MARK).exists(), "what tar said is gone, and no unpack failed");
    }

    /// A folder packed with a Mac's attributes (as a node from before its
    /// pack left them out did: `LIBARCHIVE.xattr.com.apple.provenance` on
    /// every file) unpacks with not one line of what tar says of them in
    /// what the job prints, whatever the tar: the job's own output is all
    /// there is.
    #[test]
    fn a_folder_packed_with_a_macs_attributes_unpacks_without_a_word() {
        let dir = tempdir::Dir::new("unpack-provenance");
        let tgz = with_provenance(&["a.txt", "src/b.txt", "src/c.txt"]);
        // What is in it is what GNU tar warns of, once a file, unasked.
        let gnu = std::process::Command::new("tar").arg("--warning=no-unknown-keyword").arg("--version").output().is_ok_and(|o| o.status.success());
        if gnu {
            let plain = dir.0.join("plain");
            std::fs::create_dir_all(&plain).unwrap();
            let raw = dir.0.join("raw.tgz");
            std::fs::write(&raw, &tgz).unwrap();
            let out = std::process::Command::new("tar").arg("-xozf").arg(&raw).current_dir(&plain).output().unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert_eq!(said.matches(UNKNOWN_KEYWORD_SAID).count(), 3, "the fixture is what a Mac sends: {said}");
        }
        let (out, sent, job) = unpacked_by_a_job(&dir.0, &tgz, "cat a.txt src/b.txt src/c.txt; echo done >&2");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "abc");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "done\n", "not one line of the unpack");
        assert!(!sent.exists() && !job.join(UNPACK_SAID).exists());
        // A tar the flag is unknown to (a shell function, so no file is
        // run while another test may still be writing one), that says the
        // same of a keyword. Unpacking well, that line is all it said:
        // nothing of it is left, and the command runs.
        let keyword = "echo \"tar: Ignoring unknown extended header keyword 'LIBARCHIVE.xattr.com.apple.provenance'\" >&2";
        let ok = tempdir::Dir::new("unpack-other-tar-ok");
        let tar_ok = format!("tar() {{ case \"$1\" in --warning=*) return 64;; esac; cat > /dev/null; {keyword}; return 0; }}\n");
        let (out, sent, job) = unpacked_by_a_job_after(&ok.0, &tgz, &tar_ok, "echo ran; echo done >&2");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "done\n", "not one line of the unpack");
        assert!(!sent.exists() && !job.join(UNPACK_SAID).exists() && !job.join(UNPACK_MARK).exists());
        // Failing, only that line is left out of what it says, and the
        // folder could not be unpacked.
        let bad = tempdir::Dir::new("unpack-other-tar-bad");
        let tar_bad = format!("tar() {{ case \"$1\" in --warning=*) return 64;; esac; cat > /dev/null; {keyword}; echo 'tar: a real error' >&2; return 2; }}\n");
        let (out, sent, job) = unpacked_by_a_job_after(&bad.0, &tgz, &tar_bad, "echo ran");
        assert_eq!(out.status.code(), Some(UNPACK_FAILED), "a tar that fails is a folder that could not be unpacked");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "the command never ran");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "tar: a real error\nsandbox: the folder could not be unpacked\n");
        assert!(sent.exists(), "what was sent is kept for a look");
        assert!(job.join(UNPACK_MARK).exists() && !job.join(UNPACK_SAID).exists());
    }

    /// A folder sent to a job (`tgz`), unpacked as the job's command
    /// unpacks it ([`unpack_first`]) in a work folder under `dir`, then
    /// `command` run: what it printed, what was sent and the job's files.
    fn unpacked_by_a_job(dir: &Path, tgz: &[u8], command: &str) -> (std::process::Output, PathBuf, PathBuf) {
        unpacked_by_a_job_after(dir, tgz, "", command)
    }

    /// As [`unpacked_by_a_job`], with `prelude` run first in the same
    /// shell (a `tar` function standing in for the sandbox's own).
    fn unpacked_by_a_job_after(dir: &Path, tgz: &[u8], prelude: &str, command: &str) -> (std::process::Output, PathBuf, PathBuf) {
        let job = dir.join("job");
        std::fs::create_dir_all(&job).unwrap();
        let sent = dir.join("sent.b64");
        std::fs::write(&sent, crate::pictures::base64_encode(tgz)).unwrap();
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let script = format!("{prelude}{}{command}", unpack_first(&job.to_string_lossy(), &sent.to_string_lossy(), None));
        let out = std::process::Command::new("sh").arg("-c").arg(script).current_dir(&work).output().unwrap();
        (out, sent, job)
    }

    #[cfg(unix)]
    /// A `bin` in `dir` holding a `python3` and a `perl` that never run,
    /// so a job's command runs under neither muxer ([`RUN_COMMAND`]): only
    /// `python3` where `perl_too` is false.
    fn no_muxers(dir: &Path, perl_too: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("no-muxer-bin");
        std::fs::create_dir_all(&bin).unwrap();
        let names: &[&str] = if perl_too { &["python3", "perl"] } else { &["python3"] };
        for name in names {
            std::fs::write(bin.join(name), "#!/bin/sh\nexit 1\n").unwrap();
            std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        bin
    }

    /// Whether `probe` runs here: a muxer a test cannot try where it does not.
    fn runs_here(probe: &str) -> bool {
        std::process::Command::new("sh").arg("-c").arg(format!("{probe} > /dev/null 2>&1")).status().is_ok_and(|s| s.success())
    }

    /// What a job's files say it printed, as looks read them, 16 KiB at a
    /// time ([`look_line_with_log`], [`LogDecoder`]): by stream, in the
    /// order read, a stream's pieces in a row joined; and whether it had a log.
    fn looked_said(job: &Path) -> (Vec<(pill_proto::wire::JobStream, String)>, bool) {
        let mut said: Vec<(pill_proto::wire::JobStream, Vec<u8>)> = Vec::new();
        let mut put = |stream: pill_proto::wire::JobStream, bytes: &[u8]| {
            if bytes.is_empty() {
                return;
            }
            match said.last_mut() {
                Some((s, text)) if *s == stream => text.extend_from_slice(bytes),
                _ => said.push((stream, bytes.to_vec())),
            }
        };
        let mut decoder = LogDecoder::default();
        let (mut log_at, mut out_at, mut err_at) = (0u64, 0u64, 0u64);
        loop {
            let out = std::process::Command::new("sh").arg("-c").arg(look_line_with_log(&job.to_string_lossy(), log_at, out_at, err_at, READ_LEAST)).output().unwrap();
            let seen: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)));
            let bytes = |key: &str| crate::pictures::base64_decode(seen[key].as_str().unwrap()).unwrap();
            let (log, o, e) = (bytes("log"), bytes("out"), bytes("err"));
            if log.is_empty() && o.is_empty() && e.is_empty() {
                break;
            }
            decoder.feed(log_at, &log, &mut put).unwrap();
            log_at += log.len() as u64;
            put(Stderr, &e);
            put(Stdout, &o);
            err_at += e.len() as u64;
            out_at += o.len() as u64;
        }
        (said.into_iter().map(|(s, b)| (s, String::from_utf8_lossy(&b).into_owned())).collect(), job.join(JOB_LOG).exists())
    }

    /// Whether a start's answer, one line of JSON, says the command started.
    fn said_started(stdout: &[u8]) -> bool {
        serde_json::from_slice::<Value>(stdout).is_ok_and(|v| v["started"] == true)
    }

    /// `command` started as a job in `job` ([`start_line`]), `bin` first on
    /// its `PATH`, waited for up to `within`: how it exited (as its `exit`
    /// file says), and how long it took to.
    fn run_to_exit(job: &Path, command: &str, bin: Option<&Path>, within: Duration) -> (Option<String>, Duration) {
        let mut sh = std::process::Command::new("sh");
        sh.arg("-c").arg(start_line(&job.to_string_lossy(), command, None, false)).current_dir(job.parent().unwrap());
        if let Some(bin) = bin {
            sh.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        }
        let begun = Instant::now();
        let out = sh.output().unwrap();
        assert!(said_started(&out.stdout), "{}", String::from_utf8_lossy(&out.stderr));
        while begun.elapsed() < within {
            if let Ok(x) = std::fs::read_to_string(job.join("exit")) {
                return (Some(x.trim().to_owned()), begun.elapsed());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        (None, begun.elapsed())
    }

    #[cfg(unix)]
    /// The muxers a test runs a job under here, each with the `bin` that
    /// makes its command run under it ([`no_muxers`]): Python's, then
    /// Perl's, each only where it runs.
    fn muxers(dir: &Path) -> Vec<(&'static str, Option<PathBuf>)> {
        let mut muxers = Vec::new();
        if runs_here("python3 -I -c pass") {
            muxers.push(("python3", None));
        } else {
            eprintln!("no python3 here: its muxer is not tried");
        }
        if runs_here("perl -MPOSIX -e 1") {
            muxers.push(("perl", Some(no_muxers(&dir.join("perl"), false))));
        } else {
            eprintln!("no perl here: its muxer is not tried");
        }
        muxers
    }

    /// Frames of a job's log ([`JOB_LOG`]), each a tag and its bytes.
    fn frames(pieces: &[(u8, &str)]) -> Vec<u8> {
        pieces.iter().flat_map(|(tag, text)| [&[*tag][..], &(text.len() as u32).to_be_bytes()[..], text.as_bytes()].concat()).collect()
    }

    /// A log read in pieces cut anywhere, a frame's header too, gives each
    /// stream's bytes in the order they were printed; an empty frame gives
    /// nothing.
    #[test]
    fn a_log_read_in_pieces_cut_anywhere_gives_each_frame_in_order() {
        let log = frames(&[(b'O', "out one\n"), (b'E', "err one\n"), (b'O', ""), (b'E', "err two\n"), (b'O', "out two")]);
        let want = vec![(Stdout, "out one\n".to_owned()), (Stderr, "err one\nerr two\n".to_owned()), (Stdout, "out two".to_owned())];
        let decode = |pieces: &[&[u8]]| {
            let mut said: Vec<(pill_proto::wire::JobStream, String)> = Vec::new();
            let mut d = LogDecoder::default();
            let mut at = 0u64;
            for piece in pieces {
                d.feed(at, piece, |stream, bytes| {
                    assert!(!bytes.is_empty(), "never an empty piece");
                    match said.last_mut() {
                        Some((s, text)) if *s == stream => text.push_str(std::str::from_utf8(bytes).unwrap()),
                        _ => said.push((stream, std::str::from_utf8(bytes).unwrap().to_owned())),
                    }
                })
                .unwrap();
                at += piece.len() as u64;
            }
            said
        };
        assert_eq!(decode(&[&log[..]]), want);
        for size in [1, 2, 3, 4, 5, 6, 7, 13] {
            assert_eq!(decode(&log.chunks(size).collect::<Vec<_>>()), want, "pieces of {size}");
        }
        for cut in 0..=log.len() {
            assert_eq!(decode(&[&log[..cut], &log[cut..]]), want, "cut at {cut}");
        }
        // A frame larger than a look reads, read a look at a time.
        let big = "e".repeat(READ_LEAST * 3 + 7);
        let log = frames(&[(b'E', &big), (b'O', "done\n")]);
        let said = decode(&log.chunks(READ_LEAST).collect::<Vec<_>>());
        assert_eq!(said, vec![(Stderr, big), (Stdout, "done\n".to_owned())]);
    }

    /// A tag that names no stream is said, with where it is, once: it and
    /// all after it are given as stdout, never dropped.
    #[test]
    fn a_log_tag_naming_no_stream_is_said_and_the_rest_kept_as_stdout() {
        let mut log = frames(&[(b'O', "ok\n")]);
        log.extend_from_slice(b"X\0\0\0\x02hi");
        for cut in [log.len(), 9, 10, 12] {
            let mut said: Vec<(pill_proto::wire::JobStream, Vec<u8>)> = Vec::new();
            let mut d = LogDecoder::default();
            let first = d.feed(0, &log[..cut], |s, b| said.push((s, b.to_vec())));
            let second = d.feed(cut as u64, &log[cut..], |s, b| said.push((s, b.to_vec())));
            assert_eq!([first, second].into_iter().filter_map(Result::err).collect::<Vec<_>>(), vec![LogBroken { at: 8 }], "cut at {cut}");
            let stdout: Vec<u8> = said.iter().filter(|(s, _)| *s == Stdout).flat_map(|(_, b)| b.clone()).collect();
            assert_eq!(stdout, b"ok\nX\0\0\0\x02hi", "cut at {cut}");
            assert!(said.iter().all(|(s, _)| *s == Stdout));
        }
    }

    /// A secret split over two of stdout's frames with stderr printed
    /// between them is never shown in part: each stream has its own redactor.
    #[test]
    fn a_secret_split_over_stdout_frames_with_stderr_between_is_never_shown() {
        let log = frames(&[(b'O', &SECRET[..10]), (b'E', "noise\n"), (b'O', &format!("{}\n", &SECRET[10..]))]);
        for size in [1, 5, log.len()] {
            let hidden = vec![SECRET.to_owned()];
            let (mut out, mut err) = (Redactor::new(&hidden), Redactor::new(&hidden));
            let mut shown: Vec<(pill_proto::wire::JobStream, String)> = Vec::new();
            let mut d = LogDecoder::default();
            let mut at = 0u64;
            for piece in log.chunks(size) {
                d.feed(at, piece, |stream, bytes| {
                    let text = if stream == Stdout { out.push(bytes, false) } else { err.push(bytes, false) };
                    if !text.is_empty() {
                        shown.push((stream, text));
                    }
                })
                .unwrap();
                at += piece.len() as u64;
            }
            for (stream, r) in [(Stdout, &mut out), (Stderr, &mut err)] {
                let rest = r.push(&[], true);
                if !rest.is_empty() {
                    shown.push((stream, rest));
                }
            }
            let all: String = shown.iter().map(|(_, t)| t.as_str()).collect();
            for part in [&SECRET[..4], &SECRET[..10], &SECRET[10..]] {
                assert!(!all.contains(part), "{part:?} shown, pieces of {size}: {shown:?}");
            }
            let text = |stream| shown.iter().filter(|(s, _)| *s == stream).map(|(_, t)| t.as_str()).collect::<String>();
            assert_eq!(text(Stdout), format!("{REDACTED}\n"), "pieces of {size}");
            assert_eq!(text(Stderr), "noise\n", "pieces of {size}");
        }
    }

    #[cfg(unix)]
    /// Under either muxer a job's output is read in the order it printed
    /// it: a stderr backlog past what a pipe or a look holds before its
    /// last stdout, and stderr and stdout taking turns; in a log only the
    /// sandbox's user may read; and it exits as its command did.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_jobs_output_is_read_in_the_order_it_printed_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir::Dir::new("in-order");
        for (muxer, bin) in muxers(&dir.0) {
            let job = dir.0.join(format!("backlog-{muxer}"));
            let (exit, _) = run_to_exit(&job, "head -c 200000 /dev/zero | tr '\\0' e >&2; echo done", bin.as_deref(), Duration::from_secs(20));
            assert_eq!(exit.as_deref(), Some("0"), "{muxer}");
            let (said, log) = looked_said(&job);
            assert!(log, "{muxer}: a log");
            assert!(!job.join("out").exists() && !job.join("err").exists(), "{muxer}");
            assert_eq!(said, vec![(Stderr, "e".repeat(200_000)), (Stdout, "done\n".to_owned())], "{muxer}");
            assert_eq!(std::fs::metadata(job.join(JOB_LOG)).unwrap().permissions().mode() & 0o777, 0o600, "{muxer}");
            let job = dir.0.join(format!("turns-{muxer}"));
            let (exit, _) = run_to_exit(&job, "echo e1 >&2; sleep 0.2; echo o1; sleep 0.2; printf e2 >&2; sleep 0.2; echo o2; exit 7", bin.as_deref(), Duration::from_secs(20));
            assert_eq!(exit.as_deref(), Some("7"), "{muxer}");
            let want = vec![(Stderr, "e1\n".to_owned()), (Stdout, "o1\n".to_owned()), (Stderr, "e2".to_owned()), (Stdout, "o2\n".to_owned())];
            assert_eq!(looked_said(&job), (want, true), "{muxer}");
            let job = dir.0.join(format!("signal-{muxer}"));
            let (exit, _) = run_to_exit(&job, "echo before; kill -TERM $$", bin.as_deref(), Duration::from_secs(20));
            assert_eq!(exit.as_deref(), Some("143"), "{muxer}: 128 and the signal's number");
            assert_eq!(looked_said(&job).0, vec![(Stdout, "before\n".to_owned())], "{muxer}");
        }
    }

    #[cfg(unix)]
    /// A job that left a process in the background holding its stdout and
    /// stderr open ends when its command does, all it printed read, under
    /// either muxer.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_ends_though_what_it_left_in_the_background_holds_its_output() {
        let dir = tempdir::Dir::new("background");
        for (muxer, bin) in muxers(&dir.0) {
            let job = dir.0.join(format!("left-{muxer}"));
            let (exit, took) = run_to_exit(&job, "(sleep 30) & echo done; echo said >&2", bin.as_deref(), Duration::from_secs(20));
            let said = looked_said(&job);
            let _ = std::process::Command::new("sh").arg("-c").arg(end_line(&job.to_string_lossy())).output();
            assert_eq!(exit.as_deref(), Some("0"), "{muxer}: took {took:?}");
            assert!(took < Duration::from_secs(10), "{muxer}: took {took:?}");
            let text = |stream| said.0.iter().filter(|(s, _)| *s == stream).map(|(_, t)| t.as_str()).collect::<String>();
            assert_eq!((text(Stdout), text(Stderr), said.1), ("done\n".to_owned(), "said\n".to_owned(), true), "{muxer}");
        }
    }

    #[cfg(unix)]
    /// Where neither muxer runs, a job runs as before: stdout and stderr
    /// each to a file of its own, no log, and its exit code.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_runs_with_no_muxer_as_before() {
        let dir = tempdir::Dir::new("no-muxer");
        let bin = no_muxers(&dir.0, true);
        let job = dir.0.join("plain");
        let (exit, _) = run_to_exit(&job, "echo out; echo err >&2; exit 3", Some(&bin), Duration::from_secs(20));
        assert_eq!(exit.as_deref(), Some("3"));
        assert!(!job.join(JOB_LOG).exists());
        assert_eq!(std::fs::read_to_string(job.join("out")).unwrap(), "out\n");
        assert_eq!(std::fs::read_to_string(job.join("err")).unwrap(), "err\n");
        assert_eq!(looked_said(&job), (vec![(Stderr, "err\n".to_owned()), (Stdout, "out\n".to_owned())], false));
        let line = start_line("/tmp/pill-job-x", "true", None, false);
        assert!(line.contains("else sh \"$2/cmd\" > \"$2/out\" 2> \"$2/err\" < /dev/null; fi"), "{line}");
    }

    /// A signal sent to all of a job (its session, as a provider ending its
    /// exec sends) ends its command, not the shell that says how it ended:
    /// the job is done, with its command's exit and the signal, never dead.
    /// Its command starts ignoring neither signal, under either muxer or
    /// none; one sent to that shell alone never ends a command still
    /// running; and one no signal was sent says none. In every `sh` here.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_sent_a_signal_says_which_and_how_its_command_ended() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir::Dir::new("signalled");
        let look = |job: &Path| -> Value {
            let out = std::process::Command::new("sh").arg("-c").arg(look_line(&job.to_string_lossy(), 0, 0, 1024)).output().unwrap();
            serde_json::from_slice(&out.stdout).unwrap()
        };
        let wait = |what: &str, until: &dyn Fn() -> bool| {
            let begun = Instant::now();
            while !until() {
                assert!(begun.elapsed() < Duration::from_secs(20), "never {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let plain = "grep SigIgn /proc/self/status; echo up; sleep 2; echo slept";
        let cleans = "trap 'echo cleaned; exit 0' TERM; echo up; sleep 2; echo slept";
        let all = [
            (plain, "TERM", true, "143", "TERM"),
            (plain, "HUP", true, "129", "HUP"),
            (cleans, "TERM", true, "0", "TERM"),
            (plain, "TERM", false, "0", "TERM"),
            (plain, "", false, "0", ""),
        ];
        let mut shells = 0;
        for shell in ["sh", "dash", "bash", "busybox", "mksh"] {
            let Ok(found) = std::process::Command::new("sh").arg("-c").arg(format!("command -v {shell}")).output() else { continue };
            if !found.status.success() {
                eprintln!("no {shell} here: not tried");
                continue;
            }
            shells += 1;
            // This `sh` first on the `PATH`, then what hides a muxer.
            let at = dir.0.join(shell);
            std::fs::create_dir_all(at.join("bin")).unwrap();
            let sh_at = at.join("bin/sh");
            std::os::unix::fs::symlink(String::from_utf8_lossy(&found.stdout).trim(), &sh_at).unwrap();
            assert!(std::fs::metadata(&sh_at).unwrap().permissions().mode() & 0o111 != 0);
            let mut runs = muxers(&at);
            runs.push(("none", Some(no_muxers(&at.join("none"), true))));
            for (muxer, bin) in runs {
                // Every case in the usual one; those of the exit elsewhere.
                for (n, (command, signal, whole, exit, mark)) in all.iter().enumerate().filter(|(n, _)| shell == "sh" || *n < 3) {
                    let case = format!("{shell}-{muxer}-{n}");
                    let job = at.join(&case);
                    let hides = bin.as_ref().map(|b| format!("{}:", b.display())).unwrap_or_default();
                    let path = format!("{hides}{}:{}", at.join("bin").display(), std::env::var("PATH").unwrap_or_default());
                    let out = std::process::Command::new(&sh_at).arg("-c").arg(start_line(&job.to_string_lossy(), command, None, false)).current_dir(&at).env("PATH", path).output().unwrap();
                    assert!(said_started(&out.stdout), "{case}: {}", String::from_utf8_lossy(&out.stderr));
                    let printed = || looked_said(&job).0.into_iter().map(|(_, text)| text).collect::<String>();
                    wait("up", &|| printed().contains("up\n"));
                    let pid = std::fs::read_to_string(job.join("pid")).unwrap();
                    if !signal.is_empty() {
                        let to = format!("kill -{signal} {}{}", if *whole { "-" } else { "" }, pid.trim());
                        assert!(std::process::Command::new("bash").arg("-c").arg(&to).status().unwrap().success(), "{case}");
                    }
                    wait("ended", &|| {
                        let seen = look(&job);
                        seen["done"] == true || seen["dead"] == true
                    });
                    let seen = look(&job);
                    assert_eq!((&seen["done"], &seen["dead"], &seen["exit"], &seen["signalled"]), (&json!(true), &json!(false), &json!(exit), &json!(mark)), "{case}: {seen}");
                    assert_eq!(job.join(SIGNAL_MARK).exists(), !mark.is_empty(), "{case}");
                    let said = printed();
                    assert_eq!((said.contains("slept"), said.contains("cleaned")), (!whole, *command == cleans), "{case}: {said}");
                    if let Some(ignored) = said.lines().find_map(|l| l.strip_prefix("SigIgn:")) {
                        let ignored = u64::from_str_radix(ignored.trim(), 16).unwrap();
                        assert_eq!(ignored & (1 << 14 | 1), 0, "{case}: its command ignores SIGTERM or SIGHUP: {said}");
                    }
                    // A mark that names neither is still one.
                    if n == 0 {
                        for (held, says) in [("HUP\n", "HUP"), ("", "?"), ("a\"b\n", "?"), ("TERMS", "?"), ("TERM", "TERM")] {
                            std::fs::write(job.join(SIGNAL_MARK), held).unwrap();
                            assert_eq!(look(&job)["signalled"], says, "{case}: {held:?}");
                        }
                    }
                }
            }
        }
        assert!(shells > 1, "a shell beside the usual one");
    }

    /// A job ended while its muxer is still being chosen never starts its
    /// command.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_ended_before_its_muxer_is_chosen_never_starts_its_command() {
        let dir = tempdir::Dir::new("ended-early");
        let bin = no_muxers(&dir.0, true);
        for name in ["python3", "perl"] {
            std::fs::write(bin.join(name), "#!/bin/sh\nsleep 1\nexit 1\n").unwrap();
        }
        let job = dir.0.join("job");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let ran = dir.0.join("ran");
        let line = start_line(&job.to_string_lossy(), &format!("echo ran > {}", sh_quote(&ran.to_string_lossy())), None, false);
        let out = std::process::Command::new("sh").arg("-c").arg(line).current_dir(&dir.0).env("PATH", path).output().unwrap();
        assert!(said_started(&out.stdout), "{}", String::from_utf8_lossy(&out.stderr));
        let pid = std::fs::read_to_string(job.join("pid")).unwrap();
        assert!(std::process::Command::new("bash").arg("-c").arg(format!("kill -TERM -{}", pid.trim())).status().unwrap().success());
        std::thread::sleep(Duration::from_millis(2500));
        assert!(!ran.exists() && !job.join("exit").exists() && !job.join(SIGNAL_MARK).exists());
    }

    /// As [`run_to_exit`] with none of this process's environment: only a
    /// plain `PATH` (`bin` first) and `env`.
    fn run_to_exit_bare(job: &Path, command: &str, bin: Option<&Path>, env: &[(&str, &str)], within: Duration) -> Option<String> {
        let path = format!("{}/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", bin.map(|b| format!("{}:", b.display())).unwrap_or_default());
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(start_line(&job.to_string_lossy(), command, None, false))
            .current_dir(job.parent().unwrap())
            .env_clear()
            .env("PATH", path)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(said_started(&out.stdout), "{}", String::from_utf8_lossy(&out.stderr));
        let begun = Instant::now();
        while begun.elapsed() < within {
            if let Ok(x) = std::fs::read_to_string(job.join("exit")) {
                return Some(x.trim().to_owned());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    #[cfg(unix)]
    /// A job's command gets `LC_CTYPE` as it was given, unset or `C`,
    /// under either muxer as with none: Python's own start, which sets a
    /// `C` one (or none) to `C.UTF-8` for itself, never reaches it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_jobs_command_gets_lc_ctype_as_it_was_given() {
        let dir = tempdir::Dir::new("lc-ctype");
        let mut ways = muxers(&dir.0);
        ways.push(("none", Some(no_muxers(&dir.0.join("none"), true))));
        for (muxer, bin) in ways {
            for (given, want) in [(None, "[unset]\n"), (Some("C"), "[C]\n")] {
                let job = dir.0.join(format!("{muxer}-{}", given.unwrap_or("unset")));
                let env: Vec<(&str, &str)> = given.map(|v| ("LC_CTYPE", v)).into_iter().collect();
                let exit = run_to_exit_bare(&job, "echo \"[${LC_CTYPE-unset}]\"", bin.as_deref(), &env, Duration::from_secs(20));
                assert_eq!(exit.as_deref(), Some("0"), "{muxer} {given:?}");
                assert_eq!(looked_said(&job).0, vec![(Stdout, want.to_owned())], "{muxer} {given:?}");
            }
        }
    }

    #[cfg(unix)]
    /// A job ended as [`end_line`] ends it, a `SIGTERM` to its whole
    /// session, still has what its command prints while it cleans up read:
    /// the muxer outlives the signal, so the command's last words never
    /// meet a pipe no one reads (and its `SIGPIPE`).
    #[cfg(target_os = "linux")]
    #[test]
    fn an_ended_jobs_command_still_has_what_it_prints_cleaning_up_read() {
        let dir = tempdir::Dir::new("term-cleanup");
        for (muxer, bin) in muxers(&dir.0) {
            let job = dir.0.join(format!("term-{muxer}"));
            let mark = dir.0.join(format!("cleaned-{muxer}"));
            let command = format!("trap \"sleep 0.1; echo cleaning; touch {}; exit 0\" TERM; echo ready; sleep 30 & wait", sh_quote(&mark.to_string_lossy()));
            let mut sh = std::process::Command::new("sh");
            sh.arg("-c").arg(start_line(&job.to_string_lossy(), &command, None, false)).current_dir(&dir.0);
            if let Some(bin) = &bin {
                sh.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
            }
            let out = sh.output().unwrap();
            assert!(said_started(&out.stdout), "{muxer}: {}", String::from_utf8_lossy(&out.stderr));
            let stdout = |job: &Path| looked_said(job).0.iter().filter(|(s, _)| *s == Stdout).map(|(_, t)| t.clone()).collect::<String>();
            let begun = Instant::now();
            while !stdout(&job).contains("ready") && begun.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(stdout(&job), "ready\n", "{muxer}: the command runs, its trap set");
            let leader: i32 = std::fs::read_to_string(job.join("pid")).unwrap().trim().parse().unwrap();
            // SAFETY: signals to the job's own session, which this test
            // started; no memory is touched.
            unsafe { libc::kill(-leader, libc::SIGTERM) };
            let begun = Instant::now();
            while !(mark.exists() && stdout(&job).contains("cleaning")) && begun.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let said = stdout(&job);
            unsafe { libc::kill(-leader, libc::SIGKILL) };
            assert!(mark.exists(), "{muxer}: the command's cleanup ran whole");
            assert_eq!(said, "ready\ncleaning\n", "{muxer}");
        }
    }

    /// Frames of one stream in a row read in one look are given as one
    /// piece, in order; a broken log's pieces all given before it says so.
    #[test]
    fn frames_of_one_stream_in_a_row_are_given_as_one_piece() {
        let log = frames(&[(b'O', "a"), (b'O', "b"), (b'E', "c"), (b'O', "d")]);
        let mut given: Vec<(pill_proto::wire::JobStream, String)> = Vec::new();
        LogDecoder::default().feed_coalesced(0, &log, |s, b| given.push((s, String::from_utf8_lossy(b).into_owned()))).unwrap();
        assert_eq!(given, vec![(Stdout, "ab".to_owned()), (Stderr, "c".to_owned()), (Stdout, "d".to_owned())]);
        // Across looks, each look's own: a stream's frames split over two
        // looks are two pieces, never held back past a look.
        let mut given: Vec<(pill_proto::wire::JobStream, String)> = Vec::new();
        let mut d = LogDecoder::default();
        let cut = frames(&[(b'O', "a")]).len() + 3;
        for (at, piece) in [(0, &log[..cut]), (cut, &log[cut..])] {
            d.feed_coalesced(at as u64, piece, |s, b| given.push((s, String::from_utf8_lossy(b).into_owned()))).unwrap();
        }
        assert_eq!(given, vec![(Stdout, "a".to_owned()), (Stdout, "b".to_owned()), (Stderr, "c".to_owned()), (Stdout, "d".to_owned())]);
        // Broken: what came before and the rest, all given by its return.
        let mut log = frames(&[(b'E', "e"), (b'O', "o")]);
        log.extend_from_slice(b"Zrest");
        let mut given: Vec<(pill_proto::wire::JobStream, String)> = Vec::new();
        let fed = LogDecoder::default().feed_coalesced(0, &log, |s, b| given.push((s, String::from_utf8_lossy(b).into_owned())));
        assert_eq!(fed, Err(LogBroken { at: 12 }));
        assert_eq!(given, vec![(Stderr, "e".to_owned()), (Stdout, "oZrest".to_owned())]);
    }

    /// What the job printed itself, the runner's notes (`sandbox: ...`)
    /// left out, in the order it was shown.
    fn job_said(seen: &Seen) -> String {
        seen.0.lock().unwrap().iter().filter(|(s, t)| !(*s == Stderr && t.starts_with("sandbox: "))).map(|(_, t)| t.as_str()).collect()
    }

    #[cfg(unix)]
    /// A job that printed more stderr than looks read before its last
    /// stdout has that stdout shown last, so it is never the first dropped
    /// from what is kept of its output: read in order from its log, and
    /// where it has none (no muxer runs), stderr read alone until it is
    /// caught up, then stderr before stdout.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_jobs_last_stdout_is_shown_after_the_stderr_it_printed_first() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let mut run = job_run(&plugin, "head -c 200000 /dev/zero | tr '\\0' e >&2; echo done", pill_proto::JobSandbox::default());
        run.read_most = READ_LEAST;
        let want = format!("{}done\n", "e".repeat(200_000));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.text(Stderr));
        assert_eq!(job_said(&seen), want, "under a muxer");
        no_muxers(&dir.0, true);
        std::fs::write(dir.0.join("no-muxer"), "").unwrap();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.text(Stderr));
        assert_eq!(job_said(&seen), want, "with no muxer");
        assert_eq!(seen.text(Stdout), "done\n");
    }

    #[cfg(unix)]
    /// A secret a job printed in two parts on stdout with stderr between
    /// them is shown only redacted: its stdout and stderr, though read from
    /// one log, are redacted each on its own.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_secret_split_by_stderr_in_a_jobs_log_is_shown_only_redacted() {
        let (_dir, plugin) = script("pill-sandbox-mock", MOCK);
        let command = format!("printf %s '{}'; sleep 0.3; echo noise >&2; sleep 0.3; printf '%s\\n' '{}'", &SECRET[..10], &SECRET[10..]);
        let run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let all = seen.all();
        for part in [&SECRET[..4], &SECRET[..10], &SECRET[10..]] {
            assert!(!all.contains(part), "{part:?} shown: {all}");
        }
        assert_eq!(seen.text(Stdout), format!("{REDACTED}\n"));
        assert_eq!(job_said(&seen), format!("noise\n{REDACTED}\n"), "{all}");
    }

    /// A `base64` that decodes only with `-D`, as a Mac's before macOS 13
    /// (its `-d` is not decode): the sandbox's flag is tried, never assumed.
    const OLD_MAC_BASE64: &str = "base64() { case \"$1\" in -D) command base64 -d;; -d) command base64;; *) command base64 \"$@\";; esac; }; ";

    /// A macOS sandbox's tools run the same lines: a folder sent is
    /// unpacked and a job started whichever flag its `base64` decodes with.
    #[test]
    fn the_job_lines_run_with_a_macs_base64() {
        let dir = tempdir::Dir::new("mac-base64");
        let src = dir.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "mac").unwrap();
        let tgz = dir.0.join("a.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).arg("a.txt").status().unwrap().success());
        for prelude in ["", OLD_MAC_BASE64] {
            let (out, _, _) = unpacked_by_a_job_after(&dir.0, &std::fs::read(&tgz).unwrap(), prelude, "cat a.txt; echo \"[${_pill_b64-unset}]\"");
            assert!(out.status.success(), "{prelude:?}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "mac[unset]\n", "{prelude:?}");
            let job = dir.0.join(format!("started{}", prelude.len()));
            let line = format!("{prelude}{}", start_line(&job.to_string_lossy(), "echo \"it's here\"", None, false));
            let out = std::process::Command::new("sh").arg("-c").arg(line).current_dir(&dir.0).output().unwrap();
            assert!(said_started(&out.stdout), "{prelude:?}: {}", String::from_utf8_lossy(&out.stderr));
            let exit = job.join("exit");
            for _ in 0..100 {
                if exit.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert_eq!(looked_said(&job).0, vec![(Stdout, "it's here\n".to_owned())], "{prelude:?}");
            assert_eq!(std::fs::read_to_string(&exit).unwrap().trim(), "0");
        }
        // No `setsid` (a Mac): Perl's makes the session, else its own group.
        let line = start_line("/tmp/pill-job-x", "true", None, false);
        assert!(line.contains("elif command -v perl > /dev/null 2>&1; then perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV or exit 127' sh -c"), "{line}");
        assert!(!line.contains("nohup perl"), "a session of its own holds no terminal to hang up: {line}");
        assert!(line.contains("else (set -m 2>/dev/null; nohup sh -c"), "{line}");
    }

    /// A gzipped tar of `names` (each holding the first letter of its
    /// file name), every file with a Mac's provenance attribute in the pax
    /// header before it, as macOS's bsdtar writes it unless told not to.
    fn with_provenance(names: &[&str]) -> Vec<u8> {
        let mut ar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for name in names {
            ar.append_pax_extensions([("LIBARCHIVE.xattr.com.apple.provenance", &b"AQIAAA=="[..])]).unwrap();
            let body = &name.rsplit('/').next().unwrap().as_bytes()[..1];
            let mut head = tar::Header::new_ustar();
            head.set_size(body.len() as u64);
            head.set_mode(0o644);
            head.set_entry_type(tar::EntryType::Regular);
            ar.append_data(&mut head, name, body).unwrap();
        }
        ar.into_inner().unwrap().finish().unwrap()
    }

    #[cfg(unix)]
    /// A command that exits 125 on its own (as `docker run` does) is a
    /// command that exited 125, not a folder that could not be unpacked.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_exiting_125_on_its_own_is_never_taken_for_an_unpack() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let work = dir.0.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("a.txt"), "x").unwrap();
        let (code, said, err) = pack(&dir.0, Some(&work.to_string_lossy()), &dir.0, &dir.0.join("node"));
        let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        let mut run = job_run(&plugin, "cat a.txt; exit 125", pill_proto::JobSandbox::default());
        run.folder = Some(PathBuf::from(archive));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: Some(UNPACK_FAILED), reason: None, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "x");
    }

    /// A job's session leader left a zombie no one reaps (a sandbox whose
    /// first process is no init) is gone: `kill -0` still finds it, the
    /// look does not, and says it is dead.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_zombie_session_leader_is_seen_as_dead() {
        let dir = tempdir::Dir::new("zombie");
        let d = dir.0.join("pill-job-z");
        std::fs::create_dir_all(&d).unwrap();
        let pid_file = d.join("pid");
        // The child writes its pid and ends a moment later, once its
        // parent is `sleep`, which never reaps it (ending at once, a bash
        // `sh` could reap it before its `exec`).
        let mut parent = std::process::Command::new("sh").arg("-c").arg("sh -c 'echo $$ > \"$PID_FILE\"; sleep 0.3' & exec sleep 20").env("PID_FILE", &pid_file).spawn().unwrap();
        let look = || {
            let out = std::process::Command::new("sh").arg("-c").arg(look_line(&d.to_string_lossy(), 0, 0, 1024)).output().unwrap();
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let mut seen = Value::Null;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));
            let pid = std::fs::read_to_string(&pid_file).unwrap_or_default();
            let zombie = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).ok().and_then(|s| s.rsplit_once(") ").map(|(_, rest)| rest.starts_with('Z'))).unwrap_or(false);
            if zombie {
                assert!(std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success(), "kill -0 still finds it");
                seen = look();
                break;
            }
        }
        let _ = parent.kill();
        let _ = parent.wait();
        assert_eq!((seen["dead"].clone(), seen["done"].clone(), seen["unpack_failed"].clone()), (json!(true), json!(false), json!(false)), "{seen}");
        // One that runs is not dead, and one that wrote its exit is done.
        std::fs::write(&pid_file, std::process::id().to_string()).unwrap();
        assert_eq!(look()["dead"], false);
        std::fs::write(d.join("exit"), "0\n").unwrap();
        assert_eq!((look()["done"].clone(), look()["exit"].clone()), (json!(true), json!("0")));
    }

    #[cfg(unix)]
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_secret_a_job_prints_is_never_shown_even_split_over_looks() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let gate = dir.0.join("gate");
        // The key's first twelve bytes (a whole shorter secret among them)
        // are printed, then the job waits for the gate: the rest comes in a
        // later look, never the same one.
        let (head, tail) = SECRET.split_at(12);
        let command = format!(
            "printf 'key=%s' '{head}'; printf 'err=%s' '{head}' >&2; i=0; while [ ! -f {g} ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; printf '%s\\n' '{tail}'; printf '%s' '{tail}' >&2",
            g = sh_quote(&gate.to_string_lossy())
        );
        let mut run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        run.hidden.push(SECRET[..10].to_owned());
        let seen = Seen::default();
        let into = seen.clone();
        let job = tokio::spawn(async move {
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            run_job(&run, &printed, no_stop(), None).await
        });
        let mut both = false;
        for _ in 0..400 {
            if seen.text(Stdout).contains("key=") && seen.text(Stderr).contains("err=") {
                both = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(both && !job.is_finished(), "the key's start was not seen while the job ran: {}", seen.all());
        // The shorter secret it holds is not yet replaced: it may still be
        // the longer one's start.
        let early = seen.all();
        for part in [&SECRET[..4], &SECRET[..10], &SECRET[10..], REDACTED] {
            assert!(!early.contains(part), "{part:?} shown before the key was whole: {early}");
        }
        std::fs::write(&gate, "").unwrap();
        let end = tokio::time::timeout(Duration::from_secs(20), job).await.expect("the job ended").unwrap();
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let all = seen.all();
        assert!(!all.contains(SECRET) && !all.contains(&SECRET[10..]), "{all}");
        assert_eq!(seen.text(Stdout), format!("key={REDACTED}\n"));
        // The runner's own notes come on stderr too, each one whole.
        let job_err: String = seen.0.lock().unwrap().iter().filter(|(s, t)| *s == Stderr && !t.starts_with("sandbox: ")).map(|(_, t)| t.as_str()).collect();
        assert_eq!(job_err, format!("err={REDACTED}"), "{}", seen.all());
    }

    #[test]
    fn a_secret_cut_in_two_is_held_until_it_is_whole() {
        let mut r = Redactor::new(&[SECRET[..10].to_owned(), SECRET.to_owned()]);
        let (a, b) = SECRET.split_at(7);
        let first = r.push(format!("x {a}").as_bytes(), false);
        assert!(!first.contains(a), "{first}");
        let rest = r.push(format!("{b} y é").as_bytes(), false) + &r.push(&[], true);
        assert_eq!(first + &rest, format!("x {REDACTED} y é"));
        assert_eq!(redact(&format!("[{SECRET}]"), &[&SECRET[..10], SECRET]), format!("[{REDACTED}]"), "the longest first");
    }

    fn base64url_of(text: &str) -> String {
        crate::pictures::base64_encode(text.as_bytes()).replace('+', "-").replace('/', "_").replace('=', "")
    }

    /// A token as boat.dev gives a sandbox: a JWT that says so, made up.
    fn box_token() -> String {
        format!("{}.{}.bWFkZS11cA", base64url_of(r#"{"alg":"HS256"}"#), base64url_of(r#"{"sub":"bx_0example","type":"box-scoped","scope":"host"}"#))
    }

    /// With no secret to hide, a sandbox's own token and every link's key
    /// are cut all the same, wherever the looks part them, and wherever a
    /// hub that restarts reads on from what was held back.
    #[test]
    fn a_key_in_what_is_printed_is_cut_wherever_it_is_parted() {
        let token = box_token();
        let printed = format!("é PATH=/bin\nASCII_TOKEN={token}\nASCII_TOKEN: 'an opaque one'\r\n{token} go https://h/f?_token=k3y-0&x=1 https://bot:pa55@h/r\nMAX_TOKENS=4 €");
        let want = "é PATH=/bin\nASCII_TOKEN=[redacted]\nASCII_TOKEN: '[redacted]'\r\n[redacted] go https://h/f?_token=[redacted]&x=1 https://***@h/r\nMAX_TOKENS=4 €";
        let bytes = printed.as_bytes();
        for at in 0..=bytes.len() {
            let mut r = Redactor::new(&[]);
            let first = r.push(&bytes[..at], false);
            assert!(want.starts_with(&first), "cut at {at}: {first}");
            // A hub started again: it reads what was held back again.
            let mut again = Redactor::new(&[]);
            let rest = again.push(&bytes[at - r.held_len()..], false) + &again.push(&[], true);
            assert_eq!(first.clone() + &rest, want, "restarted at {at}");
            assert_eq!(first + &r.push(&bytes[at..], false) + &r.push(&[], true), want, "cut at {at}");
        }
        for size in [1, 2, 3, 7, 40] {
            let mut r = Redactor::new(&[]);
            let shown: String = bytes.chunks(size).map(|piece| r.push(piece, false)).collect();
            assert_eq!(shown + &r.push(&[], true), want, "in pieces of {size}");
        }
        // Beside the job's own secrets: both are cut whole,
        // however they overlap, and wherever they are parted.
        let hidden = ["k3y", "PATH=/bin\nASCII", &token[..6], "one'\r\ney", "pa5"].map(str::to_owned);
        let want = "é [redacted]_TOKEN=[redacted]\nASCII_TOKEN: '[redacted] go https://h/f?_token=[redacted]&x=1 https://***@h/r\nMAX_TOKENS=4 €";
        for at in 0..=bytes.len() {
            let mut r = Redactor::new(&hidden);
            let first = r.push(&bytes[..at], false);
            let shown = first.clone() + &r.push(&bytes[at..], false) + &r.push(&[], true);
            assert_eq!(shown, want, "cut at {at}");
        }
        for size in [1, 2, 5, 40] {
            let mut r = Redactor::new(&hidden);
            let shown: String = bytes.chunks(size).map(|piece| r.push(piece, false)).collect::<String>() + &r.push(&[], true);
            assert_eq!(shown, want, "in pieces of {size}");
        }
    }

    /// What a hub that stops writes of what it held, and what the next one
    /// shows after it: no part of a key on either side, and nothing else
    /// lost, wherever the restart falls.
    #[test]
    fn what_is_held_as_the_hub_stops_is_shown_but_for_a_key() {
        let token = box_token();
        let printed = format!("Serving on http://localhost:3000 (press q)\nMAX_TOKEN=4096 ASCII_TOKEN={token}\nASCII_TOKEN = 'an 0paque one' x\nhttps://bot:pa55w@h/r h?_token=k3y-0123&x=1 {token} done Zcr3t-t0 end\n");
        let hidden = ["Zcr3t-t0".to_owned()];
        for at in 0..=printed.len() {
            let mut r = Redactor::new(&hidden);
            let mut shown = r.push(&printed.as_bytes()[..at], false);
            shown += &r.unfinished();
            assert_eq!(r.held_len(), 0);
            let mut again = Redactor::new(&hidden);
            again.go_on(&shown);
            // The one that stops goes on as the one after it does.
            let rest = again.push(&printed.as_bytes()[at..], false) + &again.push(&[], true);
            assert_eq!(rest, r.push(&printed.as_bytes()[at..], false) + &r.push(&[], true), "stopped at {at}");
            let shown = shown + &rest;
            for part in ["0paque", "aque", "pa55", "55w", "k3y", "0123", "cr3t", "t-t0", &token[token.len() - 6..], &token[2..12]] {
                assert!(!shown.contains(part), "stopped at {at}: {part} in {shown}");
            }
            // Half of a host may be a user name, so it is cut.
            let host = "Serving on http://localhost";
            let served = if at < host.len() { "Serving on http" } else { "Serving on http://localhost:3000 (press q)" };
            // An `@` may be a password's own: what follows it may go too.
            for part in [served, " (press q)\nMAX_TOKEN=4096 ASCII_TOKEN", " x\nhttps://", "/r h?_token=", "&x=1 ", " done ", " end\n"] {
                assert!(shown.contains(part), "stopped at {at}: no {part} in {shown}");
            }
        }
    }

    /// Printed with no line's end nor space, output is still shown as it
    /// comes, and never held in memory past a bound; a key in it is cut,
    /// one longer than that bound too.
    #[test]
    fn one_long_line_is_shown_as_it_comes_and_its_keys_cut() {
        let token = box_token();
        for size in [1000, 4096, 100_000, 1_000_000] {
            let line = format!("{{\"u\":\"https://h/x\",{}\"ASCII_TOKEN\":\"{token}\",{}\"q\":\"/f?_token=k3y-0&x\"}}", "\"k\":\"/d/x\",".repeat(3000), "\"eyJ\":1,".repeat(3000));
            let mut r = Redactor::new(&[]);
            let mut shown = String::new();
            for piece in line.as_bytes().chunks(size) {
                shown += &r.push(piece, false);
                assert!(r.held_len() <= KEY_HELD_MOST, "{} held", r.held_len());
            }
            shown += &r.push(&[], true);
            assert_eq!(shown, line.replace(&token, REDACTED).replace("k3y-0", REDACTED), "in pieces of {size}");
        }
        // One key longer than is held: cut once, and dropped to its end.
        for size in [1000, 5000, 100_000] {
            let printed = format!("x _token={}&y=1\n", "k3".repeat(20_000));
            let mut r = Redactor::new(&[]);
            let shown: String = printed.as_bytes().chunks(size).map(|piece| r.push(piece, false)).collect::<String>() + &r.push(&[], true);
            assert_eq!(shown, "x _token=[redacted]&y=1\n", "in pieces of {size}");
        }
        // So is one a secret begins, has in it, or begins in and goes on
        // past its line; one with a comma in it; and one in quotes.
        let x = "x".repeat(9000);
        let hidden = ["abc".to_owned(), "tail\nline2".to_owned()];
        for (printed, want) in [
            (format!("ASCII_TOKEN=abc{x} y\n"), "ASCII_TOKEN=[redacted] y\n"),
            (format!("ASCII_TOKEN={x}abc{x} y\n"), "ASCII_TOKEN=[redacted] y\n"),
            (format!("ASCII_TOKEN={x}{x}tail\nline2 y\n"), "ASCII_TOKEN=[redacted] y\n"),
            (format!("ASCII_TOKEN={x},{x},}}{x} y\n"), "ASCII_TOKEN=[redacted] y\n"),
            (format!("h?_token={x},{x},{x}&y\n"), "h?_token=[redacted]&y\n"),
            (format!("ASCII_TOKEN=\"{x} {x}; '{x}\\\" {x}\" y\n"), "ASCII_TOKEN=\"[redacted]\" y\n"),
        ] {
            for size in [1000, 8999, 9001, 100_000] {
                let mut r = Redactor::new(&hidden);
                let shown: String = printed.as_bytes().chunks(size).map(|piece| r.push(piece, false)).collect::<String>() + &r.push(&[], true);
                assert_eq!(shown, want, "in pieces of {size}");
            }
        }
        // One word that holds none is shown whole.
        let blob = format!("eyJ{}", "Ab0_".repeat(50_000));
        let mut r = Redactor::new(&[]);
        let shown: String = blob.as_bytes().chunks(777).map(|piece| r.push(piece, false)).collect::<String>() + &r.push(&[], true);
        assert_eq!(shown, blob);
    }

    #[cfg(unix)]
    /// A provider that gives every command its sandbox's own token: the
    /// job's command never has it, whatever the plugin does of it, and the
    /// rest of its environment is as it was. A secret given under the same
    /// name is the job's own.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_jobs_command_is_never_given_its_sandboxs_own_token() {
        let (_dir, plugin) = script("pill-sandbox-mock", MOCK);
        let command = "echo \"own=${ASCII_TOKEN-gone} $LC_CTYPE\"; env | grep -c ASCII_TOKEN; [ \"$ASCII_TOKEN\" = the-jobs-own ] && echo given; true";
        let mut run = job_run(&plugin, command, pill_proto::JobSandbox::default());
        run.env.push(("ASCII_TOKEN".into(), box_token()));
        run.env.push(("LC_CTYPE".into(), "C.UTF-8".into()));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "own=gone C.UTF-8\n0\n");
        run.job.push('b');
        run.secret_env.push(("ASCII_TOKEN".into(), "the-jobs-own".into()));
        run.hidden.push("the-jobs-own".into());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "own=[redacted] C.UTF-8\n1\ngiven\n");
    }

    #[cfg(unix)]
    /// A sandbox job that prints a sandbox's token all the same (a file it
    /// read), in two looks: neither part is shown, on either stream, with
    /// no secret of the job's to hide.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandboxs_token_a_job_prints_is_never_shown_even_split_over_looks() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let gate = dir.0.join("gate");
        let token = box_token();
        let (head, tail) = token.split_at(30);
        let command = format!(
            "printf 'HOME=/root\nASCII_TOKEN=%s' '{head}'; printf 'on it %s' '{head}' >&2; i=0; while [ ! -f {g} ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; printf '%s\nLANG=C\n' '{tail}'; printf '%s' '{tail}' >&2",
            g = sh_quote(&gate.to_string_lossy())
        );
        let mut run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        run.hidden.clear();
        let seen = Seen::default();
        let into = seen.clone();
        let job = tokio::spawn(async move {
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            run_job(&run, &printed, no_stop(), None).await
        });
        for _ in 0..400 {
            if seen.text(Stdout).contains("HOME=/root\n") && seen.text(Stderr).contains("on it ") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let early = seen.all();
        assert!(!job.is_finished() && early.contains("HOME=/root\n") && early.contains("on it "), "shown while it runs: {early}");
        assert!(!early.contains(&head[..8]), "{early}");
        std::fs::write(&gate, "").unwrap();
        let end = tokio::time::timeout(Duration::from_secs(20), job).await.expect("the job ended").unwrap();
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(seen.text(Stdout), "HOME=/root\nASCII_TOKEN=[redacted]\nLANG=C\n");
        assert!(seen.text(Stderr).contains("on it [redacted]") && !seen.all().contains(tail), "{}", seen.all());
    }

    /// A long secret hidden (a kept key of some kilobytes) never holds back
    /// what a job prints: each line is shown as soon as it is read, and
    /// only an end that may begin a secret waits for the next look.
    #[test]
    fn a_long_secret_holds_back_only_what_may_begin_it() {
        let key = format!("-----BEGIN KEY-----{}", "k".repeat(4096));
        let mut r = Redactor::new(&[key.clone(), SECRET.to_owned()]);
        for i in 0..5 {
            let line = format!("STEP {i} exit=0\n");
            assert_eq!(r.push(line.as_bytes(), false), line, "line {i} shown at once");
        }
        assert_eq!(r.push(b"half -----BEGIN", false), "half ", "only what may begin the key waits");
        assert_eq!(r.push(b" KEY-----kk", false), "", "it may still be the key");
        assert_eq!(r.push(b"x done\n", false), "-----BEGIN KEY-----kkx done\n", "not the key after all: shown whole");
        assert_eq!(r.push(b"sk-", false), "");
        assert_eq!(r.push(&[], true), "sk-", "the rest, at the end");
    }

    /// A shorter secret that begins a longer one, printed whole while the
    /// longer may still come: neither is shown in part, wherever the
    /// looks cut what was printed.
    #[test]
    fn a_shorter_secret_that_begins_a_longer_one_never_leaves_the_longers_end() {
        let hidden = [SECRET[..10].to_owned(), SECRET.to_owned()];
        // Multibyte characters by each secret: the cuts go through them too.
        let printed = format!("é key={SECRET}€\nshort={}é done\n", &SECRET[..10]);
        let want = redact(&printed, &[&SECRET[..10], SECRET]);
        assert_eq!(want, format!("é key={REDACTED}€\nshort={REDACTED}é done\n"));
        let bytes = printed.as_bytes();
        for at in 0..=bytes.len() {
            let mut r = Redactor::new(&hidden);
            let first = r.push(&bytes[..at], false);
            let shown = first.clone() + &r.push(&bytes[at..], false) + &r.push(&[], true);
            assert_eq!(shown, want, "cut at {at}");
            assert!(!first.contains(&SECRET[10..]) && !first.contains(&SECRET[..4]), "cut at {at}: {first}");
        }
        // And in three pieces, every way.
        for a in 0..=bytes.len() {
            for b in a..=bytes.len() {
                let mut r = Redactor::new(&hidden);
                let shown = r.push(&bytes[..a], false) + &r.push(&bytes[a..b], false) + &r.push(&bytes[b..], false) + &r.push(&[], true);
                assert_eq!(shown, want, "cut at {a} and {b}");
            }
        }
    }

    #[cfg(unix)]
    /// The regression: a job's stdout, a file in its sandbox and no
    /// terminal, arrives while the job still runs, not when it exits, even
    /// with a kept key of some kilobytes among what it hides and only a
    /// line printed (as a quiet build script prints, `STEP ... exit=0`).
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_jobs_stdout_arrives_while_it_runs_not_only_once_it_exits() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let gate = dir.0.join("gate");
        // The wait is bounded: a failed assertion leaves no loop behind.
        let command = format!(
            "echo 'STEP build exit=0'; echo 'warming' >&2; i=0; while [ ! -f {g} ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; echo 'STEP test exit=0'",
            g = sh_quote(&gate.to_string_lossy())
        );
        let mut run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        run.hidden.push(format!("-----BEGIN KEY-----{}", "k".repeat(4096)));
        let seen = Seen::default();
        let into = seen.clone();
        let job = tokio::spawn(async move {
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            run_job(&run, &printed, no_stop(), None).await
        });
        let mut before_exit = false;
        for _ in 0..400 {
            if seen.text(Stdout).contains("STEP build exit=0\n") && seen.text(Stderr).contains("warming\n") {
                before_exit = !job.is_finished();
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(before_exit, "stdout arrived only once the job exited, or never: {}", seen.all());
        assert!(seen.text(Stderr).contains("warming\n"), "{}", seen.all());
        std::fs::write(&gate, "").unwrap();
        let end = tokio::time::timeout(Duration::from_secs(20), job).await.expect("the job ended").unwrap();
        assert_eq!((end.state, end.exit_code), (JobState::Done, Some(0)), "{}", seen.all());
        assert_eq!(seen.text(Stdout), "STEP build exit=0\nSTEP test exit=0\n");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_that_could_not_be_made_leaves_nothing_and_says_why_without_its_key() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("fail-create"), "").unwrap();
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let (end, _) = run_seen(&job_run(&plugin, "true", pill_proto::JobSandbox::default()), no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Failed);
        let why = end.reason.unwrap();
        assert!(why.contains("Mock could not make a sandbox") && !why.contains(SECRET) && why.contains(REDACTED), "{why}");
        assert!(lines(&dir.0.join("made")).is_empty() && ledger.all().is_empty());
    }

    #[cfg(unix)]
    /// TEAR-W12-FU1 (R2-P2-1): a runner notes the sandbox it made at once
    /// (`note_made`, before the record hears of it), and noting it again (as
    /// `run_in_reached` does) is the same note: one per provider and sandbox,
    /// kept as the job asked, never two.
    #[test]
    fn a_made_sandbox_is_noted_once_however_often_it_is_noted() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let run = job_run(&plugin, "true", pill_proto::JobSandbox { keep: true, ttl_s: Some(3_600), ..pill_proto::JobSandbox::default() });
        note_made(&ledger, &run, "sbx-made");
        note_made(&ledger, &run, "sbx-made");
        let one = Leased { provider: run.provider_id.clone(), sandbox: "sbx-made".into(), job: run.job.clone(), doomed: false, kept: true };
        assert_eq!(ledger.all(), vec![one.clone()]);
        // Another sandbox of the same job is a note of its own.
        note_made(&ledger, &run, "sbx-other");
        assert_eq!(ledger.all().len(), 2);
        ledger.remove(&run.provider_id, "sbx-other");
        assert_eq!(ledger.all(), vec![one]);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_step_that_fails_once_the_sandbox_is_made_still_destroys_it() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("fail-exec"), "").unwrap();
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let (end, _) = run_seen(&job_run(&plugin, "true", pill_proto::JobSandbox::default()), no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Failed);
        assert_eq!(end.reason.as_deref(), Some("starting the command exited 9: exec refused"));
        let made = lines(&dir.0.join("made"));
        assert_eq!((made.len(), lines(&dir.0.join("destroyed"))), (1, made));
        assert!(ledger.all().is_empty());
    }

    #[cfg(unix)]
    /// `create` is given the thread's project and a time to live past the
    /// job's only by a plugin that says it takes them; one that says
    /// nothing is given neither, and an option pill does not know is never
    /// passed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn create_is_given_a_project_and_a_time_to_live_only_where_it_takes_them() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let d = call(&plugin, &["describe"], &[], Duration::from_secs(5)).await.and_then(|c| answer(c, "describe")).and_then(|o| described(&o)).unwrap();
        assert_eq!(d.create, ["project", "ttl"]);
        let mut run = job_run(&plugin, "true", pill_proto::JobSandbox { timeout_s: Some(600), ..pill_proto::JobSandbox::default() });
        run.project = Some("prj_01JD0000000000000000000005".into());
        run.create = d.create.clone();
        assert_eq!(run_seen(&run, no_stop(), None).await.0.state, JobState::Done);
        run.create = Vec::new();
        assert_eq!(run_seen(&run, no_stop(), None).await.0.state, JobState::Done);
        let args = lines(&dir.0.join("created-args"));
        assert_eq!(args[0], "--image default --thread thr_01JD0000000000000000000009 --project prj_01JD0000000000000000000005 --ttl 1500");
        assert_eq!(args[1], "--image default --thread thr_01JD0000000000000000000009");
    }

    /// The command writes its own pid where the test reads it.
    fn sleeper(dir: &Path) -> String {
        format!("echo $$ > {}; exec sleep 30", sh_quote(&dir.join("pid").to_string_lossy()))
    }

    async fn pid_in(path: &Path) -> i32 {
        for _ in 0..100 {
            if let Some(pid) = std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse().ok()) {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{} never held a pid", path.display());
    }

    #[cfg(unix)]
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_past_its_time_is_ended_there_and_its_sandbox_destroyed() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let asked = pill_proto::JobSandbox { timeout_s: Some(3), ..pill_proto::JobSandbox::default() };
        let started = Instant::now();
        let (end, seen) = run_seen(&job_run(&plugin, &sleeper(&dir.0), asked), no_stop(), None).await;
        assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: None, reason: Some("It ran past its 3 s and was stopped".into()), fail_over: false, timed_out: true, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        let pid = pid_in(&dir.0.join("pid")).await;
        assert!(gone_soon(pid), "the command {pid} outlived its job");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stopped_job_is_ended_there_and_its_sandbox_destroyed() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let at = dir.0.join("pid");
        tokio::spawn(async move {
            pid_in(&at).await;
            let _ = stop.send(true);
            // Held open until the job has seen it.
            tokio::time::sleep(Duration::from_secs(20)).await;
        });
        let (end, seen) = run_seen(&job_run(&plugin, &sleeper(&dir.0), pill_proto::JobSandbox::default()), stopped, None).await;
        assert_eq!(end, JobEnd::stopped(), "{}", seen.all());
        let pid = pid_in(&dir.0.join("pid")).await;
        assert!(gone_soon(pid), "the command {pid} outlived its job");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    #[cfg(unix)]
    /// A command killed without writing how it ended (out of memory, a
    /// provider that ends what `exec` started) is said gone at the next
    /// look, never left running until its time is up.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_killed_without_saying_how_it_ended_fails_at_once() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let run = job_run(&plugin, &sleeper(&dir.0), pill_proto::JobSandbox::default());
        let leader = PathBuf::from(run.dir()).join("pid");
        let command = dir.0.join("pid");
        tokio::spawn(async move {
            // Once the command runs: its session leader writes its own pid
            // first, before it starts the command (under its muxer).
            pid_in(&command).await;
            let pid = pid_in(&leader).await;
            // SAFETY: a signal to the job's own session leader, which this
            // test started; no memory is touched.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        });
        let started = Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(end.reason.as_deref().unwrap_or("").contains("is gone and never said how it ended"), "{end:?}");
        let pid = pid_in(&dir.0.join("pid")).await;
        assert!(gone_soon(pid), "what it left running {pid} outlived its job");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
    }

    fn base_of(boot: &str, init: &str, kills: &str, ran_s: u64) -> StartBaseline {
        let started_at = tokio::time::Instant::now().checked_sub(Duration::from_secs(ran_s)).unwrap();
        StartBaseline::read(started_at, &json!({ "started": true, "boot_id": boot, "init_start": init, "oom_kills": kills }))
    }

    /// What [`diagnose_line`] says of a sandbox on boot `b1`, its first
    /// process started at 7, up 100 s, nothing out of memory; with `over`.
    fn probe_said(over: Value) -> Value {
        let mut said = json!({
            "boot_id": "b1", "init_start": "7", "uptime_s": "100", "oom_kills": "0", "oom": "0", "mem_peak": "", "mem_max": "",
            "state_dir_exists": true, "state_dir_avail_kib": "", "dmesg_oom": "",
        });
        for (key, value) in over.as_object().unwrap() {
            said[key] = value.clone();
        }
        said
    }

    fn probed(over: Value) -> PostMortem {
        PostMortem::Probed(Box::new(Probe::read(&probe_said(over)).unwrap()))
    }

    const OOM_LINE: &str = "[   95.250000] Out of memory: Killed process 42 (chrome) total-vm:9000kB";

    #[test]
    fn a_lost_command_is_told_by_what_its_sandbox_was_as_it_started() {
        let base = base_of("b1", "7", "0", 30);
        let lost = |base: Option<&StartBaseline>, over: Value| diagnose_lost(base, true, &probed(over), "/tmp");
        assert_eq!(lost(Some(&base), json!({ "boot_id": "b2", "init_start": "9", "uptime_s": "12" })), "the sandbox restarted while the command ran (kernel rebooted, up 12s)");
        assert_eq!(lost(Some(&base), json!({ "boot_id": "b2", "uptime_s": "" })), "the sandbox restarted while the command ran (kernel rebooted)");
        assert_eq!(lost(Some(&base), json!({ "init_start": "9" })), "the sandbox restarted while the command ran (container restarted)");
        assert_eq!(
            lost(Some(&base), json!({ "init_start": "9", "oom_kills": "1", "dmesg_oom": OOM_LINE })),
            "the sandbox restarted while the command ran (container restarted; 1 OOM kill; kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB)"
        );
        assert_eq!(
            lost(Some(&base), json!({ "state_dir_avail_kib": "2097152" })),
            "the sandbox lost the command's files while still running (same boot, up 100s; /tmp present, 2.0 GiB free)"
        );
        assert_eq!(
            lost(Some(&base), json!({ "state_dir_exists": false, "init_start": "", "oom_kills": "2" })),
            "the sandbox lost the command's files while still running (same boot, up 100s; /tmp missing; 2 OOM kills)"
        );
        assert_eq!(lost(Some(&base), json!({ "uptime_s": "", "state_dir_avail_kib": "512000" })), "the sandbox lost the command's files while still running (same boot; /tmp present, 500 MiB free)");
        // Counted, and none since: an older line of the log is not said.
        assert_eq!(lost(Some(&base), json!({ "dmesg_oom": OOM_LINE })), "the sandbox lost the command's files while still running (same boot, up 100s; /tmp present)");
        // A new first process, its boot not known on both sides: it
        // restarted, and which of the two did is not said.
        assert_eq!(lost(Some(&base), json!({ "boot_id": "", "init_start": "9", "uptime_s": "12" })), "the sandbox restarted while the command ran (kernel or container, up 12s)");
        assert_eq!(lost(Some(&base_of("", "7", "0", 30)), json!({ "init_start": "9", "uptime_s": "" })), "the sandbox restarted while the command ran (kernel or container)");
        // Nothing noted at its start: one up for a moment may be new itself.
        assert_eq!(lost(None, json!({ "uptime_s": "8" })), "the sandbox lost the command (up only 8s: it restarted, or its files were removed)");
        let unknown = "the sandbox lost the command (it restarted, or its files were removed)";
        assert_eq!(lost(None, json!({})), unknown);
        assert_eq!(lost(None, json!({ "uptime_s": "" })), unknown);
        // A boot not known on either side is never said to be the same.
        assert_eq!(lost(Some(&base), json!({ "boot_id": "" })), unknown);
        assert_eq!(lost(Some(&base_of("", "", "", 30)), json!({})), unknown);
    }

    #[test]
    fn a_dead_command_is_told_out_of_memory_restarted_or_killed() {
        let gone = |why: &str| format!("the command is gone and never said how it ended: {why}");
        let base = base_of("b1", "7", "3", 30);
        let dead = |base: Option<&StartBaseline>, made: bool, over: Value| diagnose_dead(base, made, &probed(over));
        let mib = |n: u64| (n * 1024 * 1024).to_string();
        // Counted since its start: what was counted before is not its own.
        assert_eq!(
            dead(Some(&base), true, json!({ "oom_kills": "5", "oom": "6", "mem_peak": mib(8190), "mem_max": mib(8192), "dmesg_oom": OOM_LINE })),
            gone("ran out of memory (OOM-killed; 2 OOM kills; kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB; peak 8190 of 8192 MiB; memory limit hit 6 times)")
        );
        // No limit (v1's number for none) is never shown as one.
        assert_eq!(dead(Some(&base), true, json!({ "oom_kills": "4", "mem_peak": mib(10), "mem_max": "9223372036854771712" })), gone("ran out of memory (OOM-killed; 1 OOM kill; peak 10 MiB)"));
        assert_eq!(dead(Some(&base), true, json!({ "oom_kills": "4", "init_start": "9" })), gone("ran out of memory (OOM-killed; 1 OOM kill; container restarted)"));
        // Nothing noted at its start: all of a sandbox made for it is its own.
        assert_eq!(dead(None, true, json!({ "oom_kills": "1" })), gone("ran out of memory (OOM-killed; 1 OOM kill)"));
        assert_eq!(dead(None, false, json!({ "oom_kills": "1", "dmesg_oom": OOM_LINE })), gone("it was killed, or ran out of memory"));
        // Only the kernel's log says it.
        let logged = gone("ran out of memory (OOM-killed; kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB)");
        assert_eq!(dead(Some(&base_of("b1", "7", "", 30)), false, json!({ "oom_kills": "", "dmesg_oom": OOM_LINE })), logged);
        assert_eq!(dead(None, true, json!({ "oom_kills": "", "dmesg_oom": OOM_LINE })), logged);
        // A line from before it started, in a sandbox used before.
        assert_eq!(
            dead(Some(&base), false, json!({ "oom_kills": "3", "dmesg_oom": "[   12.000000] Out of memory: Killed process 9 (old)", "mem_max": mib(512) })),
            gone("killed without an OOM event (same boot, up 100s; limit 512 MiB)")
        );
        assert_eq!(dead(Some(&base), true, json!({ "oom_kills": "3" })), gone("killed without an OOM event (same boot, up 100s)"));
        // Counted, and none since: no line of the log says otherwise, be it
        // from moments before the start, of no time, or a driver's own.
        for line in ["[   66.000000] Out of memory: Killed process 9 (old)", "Out of memory: Killed process 9 (old)", "[   95.250000] NVRM: GPU0 Out of memory [NV_ERR_NO_MEMORY]", OOM_LINE] {
            for made in [true, false] {
                assert_eq!(dead(Some(&base), made, json!({ "oom_kills": "3", "dmesg_oom": line })), gone("killed without an OOM event (same boot, up 100s)"), "{line}");
            }
        }
        // But a container that restarted may count from none again.
        assert_eq!(
            dead(Some(&base_of("b1", "7", "0", 30)), true, json!({ "init_start": "9", "dmesg_oom": OOM_LINE })),
            gone("ran out of memory (OOM-killed; kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB; container restarted)")
        );
        // Not counted: a line that cannot be placed in time is the command's
        // only in a sandbox made for it.
        let uncounted = base_of("b1", "7", "", 30);
        for over in [
            json!({ "oom_kills": "", "dmesg_oom": "Out of memory: Killed process 42 (chrome) total-vm:9000kB" }),
            json!({ "oom_kills": "", "uptime_s": "", "dmesg_oom": OOM_LINE }),
        ] {
            assert_eq!(dead(Some(&uncounted), true, over.clone()), logged);
            assert_eq!(dead(Some(&uncounted), false, over), gone("it was killed, or ran out of memory"));
        }
        // What its cgroup keeps from when it was made is said to be that, in
        // a sandbox used before.
        assert_eq!(
            dead(Some(&base), false, json!({ "oom_kills": "4", "oom": "6", "mem_peak": mib(8190), "mem_max": mib(8192) })),
            gone("ran out of memory (OOM-killed; 1 OOM kill; peak 8190 of 8192 MiB since the sandbox started; memory limit hit 6 times since the sandbox started)")
        );
        assert_eq!(dead(Some(&base), false, json!({ "oom_kills": "3", "mem_peak": mib(10) })), gone("killed without an OOM event (same boot, up 100s; peak 10 MiB since the sandbox started)"));
        // It restarted, its kernel perhaps: what ran out of memory may not
        // be the command.
        assert_eq!(dead(Some(&base), true, json!({ "boot_id": "", "init_start": "9", "uptime_s": "4", "oom_kills": "4" })), gone("the sandbox restarted (kernel or container, up 4s; 1 OOM kill)"));
        // A restart: what ran out of memory after a new boot is not it.
        assert_eq!(dead(Some(&base), true, json!({ "boot_id": "b2", "uptime_s": "4", "oom_kills": "1" })), gone("the sandbox restarted (kernel rebooted, up 4s; 1 OOM kill)"));
        assert_eq!(dead(Some(&base), true, json!({ "init_start": "9", "oom_kills": "3" })), gone("the sandbox restarted (container restarted)"));
        // A count that cannot be read confirms nothing.
        assert_eq!(dead(Some(&base), true, json!({ "oom_kills": "" })), gone("it was killed, or ran out of memory"));
        assert_eq!(dead(Some(&base), true, json!({ "boot_id": "", "oom_kills": "3" })), gone("it was killed, or ran out of memory"));
    }

    /// A command that failed by itself is told out of memory only where a
    /// process was killed for it while it ran: any other failure says
    /// nothing, whatever its sandbox says of its memory.
    #[test]
    fn a_failed_command_is_told_out_of_memory_only_where_something_was_killed_for_it() {
        let base = base_of("b1", "7", "3", 30);
        let failed = |base: Option<&StartBaseline>, made: bool, over: Value| diagnose_exited_oom(base, made, &Probe::read(&probe_said(over)).unwrap());
        let told = |words: &str| Some(format!("a process ran out of memory while the command ran ({words})"));
        let mib = |n: u64| (n * 1024 * 1024).to_string();
        let gib = |n: u64| (n * 1024 * 1024).to_string();
        // None killed since it started.
        for made in [true, false] {
            assert_eq!(failed(Some(&base), made, json!({ "oom_kills": "3" })), None);
            assert_eq!(failed(Some(&base), made, json!({ "oom_kills": "3", "oom": "4", "mem_peak": mib(8192), "mem_max": mib(8192), "dmesg_oom": OOM_LINE, "scope_log": "x.scope: Failed with result 'oom-kill'." })), None);
            assert_eq!(failed(Some(&base), made, json!({ "oom_kills": "3", "mem_avail_kib": "1024", "mem_total_kib": gib(8) })), None, "low, and nothing killed");
        }
        // On a kernel started since, or that may have: not of this command.
        assert_eq!(failed(Some(&base), true, json!({ "boot_id": "b2", "uptime_s": "12", "oom_kills": "1", "dmesg_oom": "[    3.5] Out of memory: Killed process 9 (init)" })), None);
        assert_eq!(failed(Some(&base), true, json!({ "boot_id": "", "init_start": "9", "oom_kills": "4" })), None);
        // A sandbox used before, nothing noted of it at the start.
        assert_eq!(failed(None, false, json!({ "oom_kills": "5", "oom": "5", "mem_peak": mib(8192), "mem_max": mib(8192), "dmesg_oom": OOM_LINE })), None);
        // Killed since, in a sandbox made for it and in one used before,
        // whose own figures may be older than the command.
        let hit = json!({ "oom_kills": "4", "oom": "2", "mem_peak": mib(8190), "mem_max": mib(8192) });
        assert_eq!(failed(Some(&base), true, hit.clone()), told("1 OOM kill; peak 8190 of 8192 MiB; memory limit hit 2 times"));
        assert_eq!(failed(Some(&base), false, hit.clone()), told("1 OOM kill; peak 8190 of 8192 MiB since the sandbox started; memory limit hit 2 times since the sandbox started"));
        let mut own = hit;
        own["own"] = json!("oom mem_peak");
        assert_eq!(failed(Some(&base), false, own), told("1 OOM kill; peak 8190 of 8192 MiB; memory limit hit 2 times"));
        // All it says, in order; a container restarted counts on.
        assert_eq!(
            failed(Some(&base), true, json!({ "init_start": "9", "oom_kills": "5", "oom": "1", "mem_peak": mib(10), "dmesg_oom": OOM_LINE, "scope_log": "x.scope: Failed with result 'oom-kill'." })),
            told("2 OOM kills; kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB; peak 10 MiB; memory limit hit 1 time; scope: x.scope: Failed with result 'oom-kill'.")
        );
        assert_eq!(failed(Some(&base), true, json!({ "oom_kills": "4", "mem_max": mib(512), "mem_total_kib": gib(8) })), told("1 OOM kill; limit 512 MiB"));
        // A whole machine, whose cgroup says nothing: its memory, given
        // back by what was killed, or still low.
        assert_eq!(failed(Some(&base), true, json!({ "oom_kills": "4", "mem_avail_kib": gib(7), "mem_total_kib": gib(8) })), told("1 OOM kill; sandbox RAM 8.0 GiB"));
        assert_eq!(failed(Some(&base), true, json!({ "oom_kills": "4", "mem_avail_kib": "409600", "mem_total_kib": gib(8) })), told("1 OOM kill; memory: 400 MiB of 8.0 GiB free"));
        assert_eq!(failed(Some(&base), true, json!({ "oom_kills": "4" })), told("1 OOM kill"));
        // Only the job's own cgroup counts it, or only the kernel's log
        // says it.
        assert_eq!(failed(None, true, json!({ "oom_kills": "", "job_oom_kills": "1" })), told("1 OOM kill"));
        assert_eq!(failed(Some(&base_of("b1", "7", "", 30)), true, json!({ "oom_kills": "", "job_oom_kills": "2" })), told("2 OOM kills"));
        assert_eq!(failed(Some(&base_of("b1", "7", "", 30)), false, json!({ "oom_kills": "", "dmesg_oom": OOM_LINE })), told("kernel: Out of memory: Killed process 42 (chrome) total-vm:9000kB"));
    }

    /// What else a look found is said beside why, each only where it tells
    /// something: a limit on processes, memory left where no cgroup says
    /// any, no room or a half-written exit, and what systemd said.
    #[test]
    fn a_dead_command_is_told_with_what_else_its_sandbox_says() {
        let gone = |why: &str| format!("the command is gone and never said how it ended: {why}");
        let base = base_of("b1", "7", "3", 30);
        let dead = |base: Option<&StartBaseline>, made: bool, over: Value| diagnose_dead(base, made, &probed(over));
        let same = |over: Value| {
            let mut all = json!({ "oom_kills": "3" });
            all.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
            dead(Some(&base), true, all)
        };
        let killed = |words: &str| gone(&format!("killed without an OOM event (same boot, up 100s{words})"));
        assert_eq!(same(json!({ "pids_max_hits": "4", "pids_max": "512" })), killed("; pids limit hit (max 512)"));
        assert_eq!(same(json!({ "pids_max_hits": "1" })), killed("; pids limit hit"));
        assert_eq!(same(json!({ "pids_max_hits": "0", "pids_max": "512" })), killed(""));
        assert_eq!(dead(Some(&base), false, json!({ "oom_kills": "3", "pids_max_hits": "1", "pids_max": "9" })), killed("; pids limit hit (max 9) since the sandbox started"));
        // Its machine's memory, only where its cgroup says nothing.
        let gib = |n: f64| ((n * 1024.0 * 1024.0) as u64).to_string();
        assert_eq!(same(json!({ "mem_avail_kib": gib(1.2), "mem_total_kib": gib(16.0) })), killed("; memory: 1.2 of 16.0 GiB free"));
        assert_eq!(same(json!({ "mem_avail_kib": gib(0.5), "mem_total_kib": gib(16.0) })), killed("; memory: 512 MiB of 16.0 GiB free"));
        assert_eq!(same(json!({ "mem_avail_kib": "204800", "mem_total_kib": "512000" })), killed("; memory: 200 of 500 MiB free"));
        assert_eq!(same(json!({ "mem_avail_kib": gib(1.2) })), killed(""));
        assert_eq!(same(json!({ "mem_peak": "1048576", "mem_avail_kib": gib(1.2), "mem_total_kib": gib(16.0) })), killed("; peak 1 MiB"));
        // Room, only where there is little, or an exit was cut short.
        assert_eq!(same(json!({ "state_dir_avail_kib": "524288" })), killed(""));
        assert_eq!(same(json!({ "state_dir_avail_kib": "524287" })), killed("; disk: 512 MiB free"));
        assert_eq!(same(json!({ "state_dir_avail_kib": "0", "exit_tmp": true })), killed("; disk: exit.tmp left, 0 MiB free"));
        assert_eq!(same(json!({ "state_dir_avail_kib": "2097152", "exit_tmp": true })), killed("; disk: exit.tmp left, 2.0 GiB free"));
        assert_eq!(same(json!({ "exit_tmp": true })), killed("; disk: exit.tmp left"));
        assert_eq!(same(json!({ "scope_log": "x.scope: Killing process 7 (sh) with signal SIGKILL." })), killed("; scope: x.scope: Killing process 7 (sh) with signal SIGKILL."));
        assert_eq!(same(json!({ "scope_log": "y".repeat(160) })), killed(&format!("; scope: {}", "y".repeat(OOM_LOG_MOST))));
        // Where why is not known, memory only where little is left.
        let all = |avail: f64| {
            json!({ "boot_id": "", "oom_kills": "", "pids_max_hits": "2", "pids_max": "64", "mem_avail_kib": gib(avail), "mem_total_kib": gib(16.0),
                "state_dir_avail_kib": "1024", "exit_tmp": true, "scope_log": "x.scope: Stopping timed out." })
        };
        let clues = "pids limit hit (max 64); disk: exit.tmp left, 1 MiB free; scope: x.scope: Stopping timed out.";
        assert_eq!(dead(None, true, all(8.0)), gone(&format!("it was killed, or ran out of memory ({clues})")));
        assert_eq!(dead(None, true, all(1.0)), gone(&format!("it was killed, or ran out of memory (memory: 1.0 of 16.0 GiB free; {clues})")));
        // Out of memory by the job's own cgroup's count, only where the
        // sandbox has none, all of it the job's.
        let mut own = all(8.0);
        own["job_oom_kills"] = json!("1");
        assert_eq!(dead(None, true, own.clone()), gone(&format!("ran out of memory (OOM-killed; 1 OOM kill; {clues})")));
        assert_eq!(dead(None, false, own), gone(&format!("it was killed, or ran out of memory ({})", clues.replace("64)", "64) since the sandbox started"))));
        assert_eq!(same(json!({ "job_oom_kills": "1" })), killed(""));
        // A new boot's limits and memory are not the command's.
        let mut restarted = all(1.0);
        restarted["boot_id"] = json!("b2");
        assert_eq!(dead(Some(&base), true, restarted), gone("the sandbox restarted (kernel rebooted, up 100s; disk: exit.tmp left, 1 MiB free; scope: x.scope: Stopping timed out.)"));
    }

    /// Why a job was cut short by a signal from outside it says how its
    /// command ended first, then what its sandbox says.
    #[test]
    fn a_job_cut_short_by_a_signal_is_told_with_what_its_sandbox_says() {
        let base = base_of("b1", "7", "3", 30);
        let said = |made: bool, signal: &str, seen: &PostMortem| diagnose_signalled(Some(&base), made, seen, signal, "command exited 143".into());
        let mib = |n: u64| (n * 1024 * 1024).to_string();
        let oom = json!({ "oom_kills": "4", "oom": "2", "mem_peak": mib(80), "mem_max": mib(100), "pids_max_hits": "1", "pids_max": "9" });
        assert_eq!(
            said(true, "TERM", &probed(oom.clone())),
            "the job was killed by SIGTERM (command exited 143; 1 OOM kill; same boot, up 100s; peak 80 of 100 MiB; memory limit hit 2 times; pids limit hit (max 9))"
        );
        // Each of the sandbox's own figures, and none of the job's, may be
        // of before it in a sandbox used before.
        let mut own = oom;
        let since = " since the sandbox started";
        for (figures, peak, limit, pids) in [("", since, since, since), (" mem_peak", "", since, since), (" oom", since, "", since), (" oom mem_peak pids_max_hits", "", "", "")] {
            own["own"] = json!(figures);
            assert_eq!(
                said(false, "TERM", &probed(own.clone())),
                format!("the job was killed by SIGTERM (command exited 143; 1 OOM kill; same boot, up 100s; peak 80 of 100 MiB{peak}; memory limit hit 2 times{limit}; pids limit hit (max 9){pids})")
            );
        }
        let low = json!({ "oom_kills": "3", "mem_avail_kib": "1048576", "mem_total_kib": "16777216" });
        assert_eq!(said(true, "HUP", &probed(low.clone())), "the job was killed by SIGHUP (command exited 143; same boot, up 100s; memory: 1.0 of 16.0 GiB free)");
        // A new boot's memory and limits are not of the job.
        let mut restarted = low;
        for (key, value) in [("boot_id", "b2"), ("uptime_s", "4"), ("oom_kills", "1"), ("pids_max_hits", "1"), ("scope_log", "x.scope: Stopping")] {
            restarted[key] = json!(value);
        }
        assert_eq!(said(true, "TERM", &probed(restarted)), "the job was killed by SIGTERM (command exited 143; kernel rebooted, up 4s; scope: x.scope: Stopping)");
        assert_eq!(said(true, "?", &PostMortem::Unanswered(None)), "the job was killed by a signal (command exited 143)");
        assert_eq!(said(true, "TERM", &PostMortem::Unanswered(Some("stopped".into()))), "the job was killed by SIGTERM (command exited 143; the sandbox stopped while the command ran)");
    }

    #[test]
    fn a_sandbox_that_cannot_be_looked_into_is_told_by_its_state() {
        let said = |state: Option<&str>| {
            let seen = PostMortem::Unanswered(state.map(str::to_owned));
            (diagnose_lost(None, true, &seen, "/tmp"), diagnose_dead(None, true, &seen))
        };
        let gone = "the command is gone and never said how it ended: ";
        for (state, why) in [("stopped", "the sandbox stopped while the command ran"), ("not_found", "the sandbox disappeared while the command ran")] {
            assert_eq!(said(Some(state)), (why.to_owned(), format!("{gone}{why}")));
        }
        for state in [Some("running"), None] {
            assert_eq!(said(state), ("the sandbox lost the command (it restarted, or its files were removed)".into(), format!("{gone}it was killed, or ran out of memory")));
        }
        assert!(Probe::read(&Value::Null).is_none());
        assert!(Probe::read(&json!({ "started": true })).is_none(), "another line's answer");
    }

    #[test]
    fn a_moment_is_said_in_utc_to_the_second() {
        assert_eq!(utc_second(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_second(1_797_992_409_696), "2026-12-23T02:20:09Z");
    }

    /// The signs a start and a look at a dead command read, by real `sh`,
    /// from cgroup v2's files and v1's (a `cat` that reads them from
    /// `files`), and a kernel log of characters JSON does not take.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_a_sandbox_was_is_read_as_json_whatever_it_holds() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, _) = script("unused", "");
        let (bin, files) = (dir.0.join("bin"), dir.0.join("files"));
        std::fs::create_dir_all(&bin).unwrap();
        let shim = |name: &str, body: &str| {
            std::fs::write(bin.join(name), format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let quoted = sh_quote(&files.to_string_lossy());
        shim("cat", &format!("PATH=${{PATH#*:}}; case \"$1\" in /sys/fs/cgroup/*) exec cat {quoted}\"/${{1#/sys/fs/cgroup/}}\" ;; /proc/vmstat) exec cat {quoted}/vmstat ;; *) exec cat \"$@\" ;; esac"));
        shim("dmesg", "printf '[    1.0] Killed process 1 (old)\\n[   95.2] Out of memory: Killed process 42 (\"a\\\\b\\t\\303\\251) %0200d\\n[   96.0] eth0: up\\n' 7");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let state = dir.0.join("it's state");
        let job = dir.0.join("it's job");
        let run = |line: String, path: &str| -> Value {
            let out = std::process::Command::new("/bin/sh").arg("-c").arg(line).env("PATH", path).current_dir(&dir.0).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            serde_json::from_slice(&out.stdout).unwrap_or_else(|err| panic!("{err}: {}", String::from_utf8_lossy(&out.stdout)))
        };
        let look = |path: &str| run(diagnose_line(&state.to_string_lossy(), &job.to_string_lossy()), path);
        let write = |name: &str, text: &str| {
            let to = files.join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, text).unwrap();
        };
        // Neither: the kernel's own count, only at its root cgroup, whatever
        // this machine's is (its cgroup files looked for in `files`).
        write("vmstat", "pgfault 12\noom_kill 6\n");
        let kills = || Probe::read(&run(diagnose_line(&state.to_string_lossy(), &job.to_string_lossy()).replace("/sys/fs/cgroup", &quoted), &path)).unwrap().oom_kills;
        assert_eq!(kills(), None, "no cgroup v2");
        write("cgroup.controllers", "memory\n");
        assert_eq!(kills(), Some(6), "a root cgroup");
        write("cgroup.type", "domain\n");
        assert_eq!(kills(), None, "a cgroup of its own");
        // v1 only, then v2 beside it, which is read first.
        write("memory/memory.oom_control", "oom_kill_disable 0\nunder_oom 0\noom_kill 4\n");
        write("memory/memory.max_usage_in_bytes", "1048576\n");
        write("memory/memory.limit_in_bytes", "9223372036854771712\n");
        let v1 = Probe::read(&look(&path)).unwrap();
        assert_eq!((v1.oom_kills, v1.oom, v1.mem_peak, v1.mem_max), (Some(4), None, Some(1_048_576), None), "{v1:?}");
        assert!(!v1.state_dir_exists && v1.state_dir_avail_kib.is_none(), "{v1:?}");
        write("memory.events", "low 0\nhigh 0\nmax 9\noom 3\noom_kill 2\noom_group_kill 0\n");
        write("memory.peak", "2097152\n");
        write("memory.max", "max\n");
        std::fs::create_dir_all(&state).unwrap();
        let v2 = Probe::read(&look(&path)).unwrap();
        assert_eq!((v2.oom_kills, v2.oom, v2.mem_peak, v2.mem_max), (Some(2), Some(3), Some(2_097_152), None), "{v2:?}");
        write("memory.max", "4194304\n");
        assert_eq!(Probe::read(&look(&path)).unwrap().mem_max, Some(4_194_304));
        assert!(v2.state_dir_exists && v2.state_dir_avail_kib.is_some(), "{v2:?}");
        let log = v2.dmesg_oom.clone().unwrap();
        assert!(log.starts_with("[   95.2] Out of memory: Killed process 42 (ab) 000") && log.len() == 160, "{log}");
        // The same signs at a start, none of them given to its command.
        let said = run(start_line(&job.to_string_lossy(), "env | grep -c _pill_", None, false), &path);
        let base = StartBaseline::read(tokio::time::Instant::now(), &said);
        assert_eq!((said["started"].clone(), base.oom_kills), (json!(true), Some(2)), "{said}");
        assert!(base.boot_id.is_some() && base.boot_id == v2.boot_id, "{said}");
        assert!(base.init_start.is_some() && base.init_start == v2.init_start, "{said}");
        let begun = Instant::now();
        while !job.join("exit").exists() && begun.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(looked_said(&job).0, vec![(Stdout, "0\n".to_owned())]);
        // A sandbox with none of the tools it reads them with.
        let bare = look("/nowhere");
        let none = Probe::read(&bare).unwrap();
        assert!(none.state_dir_exists && none.boot_id.is_none() && none.oom_kills.is_none() && none.dmesg_oom.is_none(), "{bare}");
    }

    /// The cgroup a job started in is noted, and its figures are read first
    /// at a look; but for a path that leads out of it, or none, the
    /// sandbox's are, as before. By real `sh`, on files of its own.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_jobs_own_cgroup_is_noted_and_read_first() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir::Dir::new("job-cgroup");
        let (bin, root, job) = (dir.0.join("bin"), dir.0.join("it's cgroup"), dir.0.join("it's job"));
        let write = |to: PathBuf, text: &str| {
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, text).unwrap();
        };
        write(
            bin.join("journalctl"),
            &format!("#!/bin/sh\necho \"$*\" >> {}\nprintf 'Started x.\\nx.scope: Killed by \"\\\\signal\\303\\251 9\\nx.scope: Consumed 3min 12s CPU time, 15.8G memory peak.\\nbye\\n'\n", sh_quote(&dir.0.join("asked").to_string_lossy())),
        );
        std::fs::set_permissions(bin.join("journalctl"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let own = dir.0.join("proc-cgroup");
        let run = |line: String| -> Value {
            let line = line
                .replace("/sys/fs/cgroup", &sh_quote(&root.to_string_lossy()))
                .replace("/proc/meminfo", &sh_quote(&dir.0.join("meminfo").to_string_lossy()))
                .replace("/proc/self/cgroup", &sh_quote(&own.to_string_lossy()));
            let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
            let out = std::process::Command::new("/bin/sh").arg("-c").arg(line).env("PATH", path).current_dir(&dir.0).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            serde_json::from_slice(&out.stdout).unwrap_or_else(|err| panic!("{err}: {}", String::from_utf8_lossy(&out.stdout)))
        };
        let start = || {
            assert_eq!(run(start_line(&job.to_string_lossy(), "true", None, false))["started"], true);
            // Ended, so the next one's start finds nothing written there.
            let begun = Instant::now();
            while !job.join("exit").exists() {
                assert!(begun.elapsed() < Duration::from_secs(20), "never ended");
                std::thread::sleep(Duration::from_millis(20));
            }
            std::fs::read_to_string(job.join("cgroup")).ok()
        };
        // None to note: unread, v1 only, or the root one.
        assert_eq!(start(), None);
        for none in ["", "4:memory:/a\n", "0::/\n"] {
            write(own.clone(), none);
            assert_eq!(start(), None, "{none:?}");
        }
        let scope = "/user.slice/user@1000.service/ascii-cmd-1:2.scope";
        write(own.clone(), &format!("4:memory:/a\n0::{scope}\n"));
        assert_eq!(start(), Some(format!("{scope}\n")));

        let look = || Probe::read(&run(diagnose_line(&dir.0.to_string_lossy(), &job.to_string_lossy()))).unwrap();
        let in_scope = |name: &str| root.join(&scope[1..]).join(name);
        write(dir.0.join("meminfo"), "MemTotal:       16777216 kB\nMemFree:  5 kB\nMemAvailable:    1258291 kB\n");
        write(root.join("memory.events"), "low 0\noom 7\noom_kill 5\n");
        write(root.join("memory.peak"), "900\n");
        write(root.join("memory.max"), "1000\n");
        write(root.join("pids.events"), "max 0\n");
        // Its own gone already (a scope is, once all in it ended).
        let p = look();
        assert_eq!((p.oom_kills, p.job_oom_kills, p.oom, p.mem_peak, p.mem_max), (Some(5), None, Some(7), Some(900), Some(1000)), "{p:?}");
        assert_eq!((p.pids_max_hits, p.pids_max, p.mem_avail_kib, p.mem_total_kib), (None, None, Some(1_258_291), Some(16_777_216)), "{p:?}");
        assert_eq!(p.scope_log.as_deref(), Some("x.scope: Killed by signal 9"));
        assert!(p.own.is_empty(), "{p:?}");
        assert_eq!(lines(&dir.0.join("asked")), ["--user -u ascii-cmd-1:2.scope -n 8 --no-pager -o cat"]);
        // Its own first; one it has none of, or no limit, the sandbox's. The
        // count its start read is still the sandbox's.
        write(in_scope("memory.events"), "oom 2\noom_kill 1\n");
        write(in_scope("memory.peak"), "80\n");
        write(in_scope("memory.max"), "max\n");
        write(in_scope("pids.events"), "max 3\n");
        write(in_scope("pids.max"), "64\n");
        let p = look();
        assert_eq!((p.oom_kills, p.job_oom_kills, p.oom, p.mem_peak, p.mem_max), (Some(5), Some(1), Some(2), Some(80), Some(1000)), "{p:?}");
        assert_eq!((p.pids_max_hits, p.pids_max), (Some(3), Some(64)), "{p:?}");
        assert_eq!(p.own, ["oom", "mem_peak", "pids_max_hits"]);
        write(in_scope("memory.max"), "100\n");
        write(in_scope("memory.events"), "oom 0\noom_kill 0\n");
        write(in_scope("pids.events"), "max 0\n");
        write(root.join("pids.events"), "max 6\n");
        write(root.join("pids.max"), "max\n");
        let p = look();
        assert_eq!((p.job_oom_kills, p.oom, p.mem_max, p.pids_max_hits, p.pids_max), (Some(0), Some(7), Some(100), Some(6), None), "{p:?}");
        assert_eq!(p.own, ["mem_peak"]);
        // A path that leads out of it is never read, nor its scope asked of.
        write(dir.0.join("out.scope/memory.peak"), "666\n");
        for bad in ["/../out.scope", "/user.slice/../../out.scope", "../out.scope", "user.slice", "/.\\./out.scope", "/", ""] {
            write(job.join("cgroup"), &format!("{bad}\n"));
            let p = look();
            assert_eq!((p.mem_peak, p.job_oom_kills, p.scope_log.as_deref()), (Some(900), None, None), "{bad:?}: {p:?}");
        }
        assert_eq!(lines(&dir.0.join("asked")).len(), 3);
        // Why it ended, never what systemd (v255 on) says it used after.
        write(bin.join("journalctl"), "#!/bin/sh\necho 'x.scope: Failed with result '\\''oom-kill'\\''.'\necho 'x.scope: Consumed 3min 12s CPU time, 15.8G memory peak.'\n");
        write(job.join("cgroup"), &format!("{scope}\n"));
        assert_eq!(look().scope_log.as_deref(), Some("x.scope: Failed with result 'oom-kill'."));
        // An exit cut short.
        assert!(!p.exit_tmp);
        write(job.join("exit.tmp"), "1");
        assert!(look().exit_tmp);
    }

    /// The one line on stderr that says when a command was lost or died,
    /// said before its sandbox is destroyed, with the reason it ended with.
    #[cfg(target_os = "linux")]
    fn said_gone(seen: &Seen, what: &str, end: &JobEnd) {
        let stderr = seen.text(Stderr);
        let lines: Vec<&str> = stderr.lines().collect();
        let mark = format!("sandbox: command {what} at ");
        let at = lines.iter().position(|l| l.starts_with(&mark)).unwrap_or_else(|| panic!("never said: {stderr}"));
        let (when, why) = lines[at][mark.len()..].split_at("2026-12-23T02:20:09Z".len());
        assert!(when.ends_with('Z') && chrono::DateTime::parse_from_rfc3339(when).is_ok(), "{stderr}");
        assert_eq!(why.strip_prefix(": "), end.reason.as_deref(), "{stderr}");
        let destroyed = lines.iter().position(|l| l.starts_with("sandbox: destroyed ")).unwrap_or_else(|| panic!("never destroyed: {stderr}"));
        assert!(at < destroyed, "{stderr}");
        assert_eq!(stderr.matches(&mark).count(), 1, "{stderr}");
    }

    /// A job whose own files are removed once it printed a line it never
    /// ended.
    #[cfg(target_os = "linux")]
    fn losing(plugin: &Path) -> JobRun {
        let mut run = job_run(plugin, "", pill_proto::JobSandbox::default());
        run.command = format!("printf 'no line end' >&2; sleep 1; rm -rf {}; sleep 5", sh_quote(&run.dir()));
        run
    }

    /// A job whose own session leader is killed, as the kernel would.
    #[cfg(target_os = "linux")]
    fn dying(plugin: &Path) -> JobRun {
        let mut run = job_run(plugin, "", pill_proto::JobSandbox::default());
        run.command = format!("kill -9 $(cat {}/pid); sleep 5", sh_quote(&run.dir()));
        run
    }

    /// Its files removed, in a sandbox that did not restart: said so, by
    /// what this machine says of itself, on a line of its own.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_whose_files_were_removed_is_said_lost_in_a_sandbox_still_running() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let (end, seen) = run_seen(&losing(&plugin), no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.starts_with("the sandbox lost the command's files while still running (same boot, up ") && why.contains("/state present, "), "{why}");
        said_gone(&seen, "lost", &end);
        assert!(seen.text(Stderr).contains("no line end\nsandbox: command lost at "), "{}", seen.text(Stderr));
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 1, "looked into once");
        // A job that ends as it should is never looked into.
        let (end, seen) = run_seen(&job_run(&plugin, "true", pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_lost_as_its_sandbox_restarted_says_how() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let start = json!({ "started": true, "boot_id": "b1", "init_start": "7", "oom_kills": "0" });
        std::fs::write(dir.0.join("start-says"), start.to_string()).unwrap();
        for (over, why) in [
            (json!({ "boot_id": "b2", "uptime_s": "3" }), "the sandbox restarted while the command ran (kernel rebooted, up 3s)"),
            (json!({ "init_start": "8" }), "the sandbox restarted while the command ran (container restarted)"),
        ] {
            std::fs::write(dir.0.join("diag-says"), probe_said(over).to_string()).unwrap();
            let (end, seen) = run_seen(&losing(&plugin), no_stop(), None).await;
            assert_eq!((end.state, end.reason.as_deref()), (JobState::Failed, Some(why)), "{}", seen.all());
            said_gone(&seen, "lost", &end);
        }
        // Not looked into: its provider's word, else as little as is known.
        std::fs::write(dir.0.join("diag-fails"), "").unwrap();
        for (state, why) in [
            ("stopped", "the sandbox stopped while the command ran"),
            ("not_found", "the sandbox disappeared while the command ran"),
            ("error", "the sandbox lost the command (it restarted, or its files were removed)"),
        ] {
            std::fs::write(dir.0.join("status-says"), state).unwrap();
            // `status-says` is answered once a look was asked.
            let _ = std::fs::remove_file(dir.0.join("looked"));
            let (end, seen) = run_seen(&losing(&plugin), no_stop(), None).await;
            assert_eq!((end.state, end.reason.as_deref()), (JobState::Failed, Some(why)), "{}", seen.all());
            said_gone(&seen, "lost", &end);
        }
    }

    /// Out of memory or not, by what was counted since it started; a secret
    /// in the kernel's log is hidden in the note and the reason both.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dead_command_says_whether_it_ran_out_of_memory() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let start = json!({ "started": true, "boot_id": "b1", "init_start": "7", "oom_kills": "1" });
        std::fs::write(dir.0.join("start-says"), start.to_string()).unwrap();
        let hidden = "a-kept-key-only-the-job-hides";
        let log = format!("[   99.5] Out of memory: Killed process 42 ({hidden})");
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "2", "dmesg_oom": log })).to_string()).unwrap();
        let mut run = dying(&plugin);
        run.hidden.push(hidden.into());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        let why = format!("the command is gone and never said how it ended: ran out of memory (OOM-killed; 1 OOM kill; kernel: Out of memory: Killed process 42 ({REDACTED}))");
        assert_eq!((end.state, end.reason.as_deref()), (JobState::Failed, Some(why.as_str())), "{}", seen.all());
        said_gone(&seen, "died", &end);
        assert!(!seen.all().contains(hidden), "{}", seen.all());
        // In what systemd said too, hidden before it is cut.
        let log = format!("{} {hidden} end", "x".repeat(OOM_LOG_MOST - 5));
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "1", "scope_log": log })).to_string()).unwrap();
        let mut run = dying(&plugin);
        run.hidden.push(hidden.into());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("killed without an OOM event (same boot, up 100s; scope: xxx") && why.contains(&format!("x {}", &REDACTED[..4])), "{why}");
        assert!(!seen.all().contains(&hidden[..4]) && !why.contains(&hidden[..4]), "{}", seen.all());
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "1" })).to_string()).unwrap();
        let (end, seen) = run_seen(&dying(&plugin), no_stop(), None).await;
        let why = "the command is gone and never said how it ended: killed without an OOM event (same boot, up 100s)";
        assert_eq!((end.state, end.reason.as_deref()), (JobState::Failed, Some(why)), "{}", seen.all());
        said_gone(&seen, "died", &end);
    }

    /// A command that fails by itself as a process of its own ran out of
    /// memory keeps its exit code and says why, on a line of its own before
    /// its sandbox is destroyed, a secret hidden in both. One that fails
    /// otherwise says nothing more, and one that passes is never looked into.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_command_says_when_it_ran_out_of_memory_and_keeps_its_exit_code() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let start = json!({ "started": true, "boot_id": "b1", "init_start": "7", "oom_kills": "1" });
        std::fs::write(dir.0.join("start-says"), start.to_string()).unwrap();
        let hidden = "a-kept-key-only-the-job-hides";
        let mib = |n: u64| (n * 1024 * 1024).to_string();
        let log = format!("[   99.5] Out of memory: Killed process 42 ({hidden})");
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "2", "oom": "1", "mem_peak": mib(8190), "mem_max": mib(8192), "dmesg_oom": log })).to_string()).unwrap();
        let mut run = job_run(&plugin, "printf 'no line end' >&2; exit 101", pill_proto::JobSandbox::default());
        run.hidden.push(hidden.into());
        let id = create_sandbox(&run).await.unwrap_or_else(|_| panic!("not made"));
        let seen = Seen::default();
        let into = seen.clone();
        let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
        let (reached, end) = run_in_reached(&run, id, true, job_deadline(&run.asked), &printed, no_stop(), None).await;
        let why = format!("a process ran out of memory while the command ran (1 OOM kill; kernel: Out of memory: Killed process 42 ({REDACTED}); peak 8190 of 8192 MiB; memory limit hit 1 time)");
        assert_eq!((end.state, end.exit_code, end.reason.as_deref()), (JobState::Failed, Some(101), Some(why.as_str())), "{}", seen.all());
        assert!(!end.fail_over && !end.timed_out && !end.retry_fresh, "{end:?}");
        assert_eq!(reached, Reached::Started);
        let stderr = seen.text(Stderr);
        let at = stderr.find(&format!("no line end\nsandbox: {why}\n")).unwrap_or_else(|| panic!("never said: {stderr}"));
        assert!(at < stderr.find("sandbox: destroyed ").unwrap(), "{stderr}");
        assert_eq!(stderr.matches("ran out of memory").count(), 1, "{stderr}");
        assert!(!seen.all().contains(hidden), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 1, "looked into once");
        // Failed, and nothing killed for want of memory.
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "1", "mem_peak": mib(8190), "mem_max": mib(8192), "dmesg_oom": log })).to_string()).unwrap();
        let (end, seen) = run_seen(&job_run(&plugin, "exit 1", pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.reason.as_deref()), (JobState::Failed, Some(1), None), "{}", seen.all());
        assert!(!seen.all().contains("ran out of memory"), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 2);
        // Passed, though something was killed meanwhile: never looked into.
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "oom_kills": "2" })).to_string()).unwrap();
        let (end, seen) = run_seen(&job_run(&plugin, "true", pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.reason.as_deref()), (JobState::Done, Some(0), None), "{}", seen.all());
        assert!(!seen.all().contains("ran out of memory"), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 2, "passed, never looked into");
    }

    /// A failed command whose sandbox cannot be looked into, or that is
    /// asked to stop meanwhile, ends as it exited, its provider never asked
    /// its sandbox's state for it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_command_keeps_its_exit_code_when_its_sandbox_cannot_be_looked_into() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        // Noted in `said-states` when asked, once a look was.
        std::fs::write(dir.0.join("status-says"), "stopped").unwrap();
        let ended_as_it_exited = |end: &JobEnd, code: i32, seen: &Seen| {
            assert_eq!(*end, JobEnd { state: JobState::Failed, exit_code: Some(code), reason: None, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
            assert!(!seen.all().contains("ran out of memory"), "{}", seen.all());
            assert!(lines(&dir.0.join("said-states")).is_empty(), "its state was asked");
        };
        std::fs::write(dir.0.join("diag-fails"), "").unwrap();
        let (end, seen) = run_seen(&job_run(&plugin, "exit 101", pill_proto::JobSandbox::default()), no_stop(), None).await;
        ended_as_it_exited(&end, 101, &seen);
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 1);
        // Stopped while it is looked into.
        std::fs::remove_file(dir.0.join("diag-fails")).unwrap();
        std::fs::remove_file(dir.0.join("diagnosed")).unwrap();
        std::fs::remove_file(dir.0.join("looked")).unwrap();
        std::fs::write(dir.0.join("diag-hangs"), "").unwrap();
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let diagnosed = dir.0.join("diagnosed");
        tokio::spawn(async move {
            while !diagnosed.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let _ = stop.send(true);
            // Held open until the job has seen it.
            tokio::time::sleep(Duration::from_secs(20)).await;
        });
        let begun = Instant::now();
        let (end, seen) = run_seen(&job_run(&plugin, "exit 7", pill_proto::JobSandbox::default()), stopped, None).await;
        ended_as_it_exited(&end, 7, &seen);
        assert!(begun.elapsed() < DIAG_WITHIN, "{:?}", begun.elapsed());
    }

    /// A job that sends `signal` to all of itself, as from outside, once its
    /// muxer reads what it prints.
    #[cfg(target_os = "linux")]
    fn signalled(plugin: &Path, before: &str, signal: &str) -> JobRun {
        let mut run = job_run(plugin, "", pill_proto::JobSandbox::default());
        run.command = format!("{before}sleep 0.5; kill -{signal} -$(cat {}/pid); sleep 5", sh_quote(&run.dir()));
        run
    }

    /// All of a job sent `SIGTERM` or `SIGHUP` from outside it fails as its
    /// sandbox's doing, with no exit code of its own: never as passed, of a
    /// command that cleans up and exits 0. Why says the signal, how the
    /// command exited and what its sandbox says, looked into once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_job_whose_session_is_ended_from_outside_fails_saying_so() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let start = json!({ "started": true, "boot_id": "b1", "init_start": "7", "oom_kills": "0" });
        std::fs::write(dir.0.join("start-says"), start.to_string()).unwrap();
        let hidden = "a-kept-key-only-the-job-hides";
        let log = format!("x.scope: Stopping ({hidden})");
        std::fs::write(dir.0.join("diag-says"), probe_said(json!({ "scope_log": log })).to_string()).unwrap();
        for (n, (before, signal, exit)) in [("", "TERM", 143), ("trap 'exit 0' TERM; ", "TERM", 0), ("", "HUP", 129)].into_iter().enumerate() {
            let mut run = signalled(&plugin, before, signal);
            run.hidden.push(hidden.into());
            let (end, seen) = run_seen(&run, no_stop(), None).await;
            let why = format!("the job was killed by SIG{signal} (command exited {exit}; same boot, up 100s; scope: x.scope: Stopping ({REDACTED}))");
            assert_eq!((end.state, end.exit_code, end.reason.as_deref()), (JobState::Failed, None, Some(why.as_str())), "{}", seen.all());
            assert!(!end.fail_over && !end.timed_out, "{end:?}");
            said_gone(&seen, "killed", &end);
            assert_eq!(lines(&dir.0.join("diagnosed")).len(), n + 1, "looked into once");
        }
        // One no signal was sent is passed, and never looked into.
        let (end, seen) = run_seen(&job_run(&plugin, "true", pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.exit_code), (JobState::Done, Some(0)), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("diagnosed")).len(), 3);
    }

    /// A stop asked of a job already cut short from outside, while its
    /// sandbox is looked into, ends it as stopped, never as failed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_asked_of_a_job_ended_from_outside_is_a_stop() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("diag-hangs"), "").unwrap();
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let diagnosed = dir.0.join("diagnosed");
        tokio::spawn(async move {
            while !diagnosed.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let _ = stop.send(true);
            // Held open until the job has seen it.
            tokio::time::sleep(Duration::from_secs(20)).await;
        });
        let (end, seen) = run_seen(&signalled(&plugin, "", "TERM"), stopped, None).await;
        assert_eq!(end, JobEnd::stopped(), "{}", seen.all());
    }

    /// A look into it that never answers: a stop asked meanwhile ends the
    /// job as stopped, and its time running out keeps the failure it had.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_into_a_lost_sandbox_that_hangs_never_holds_the_job() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("diag-hangs"), "").unwrap();
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let diagnosed = dir.0.join("diagnosed");
        tokio::spawn(async move {
            while !diagnosed.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let _ = stop.send(true);
            // Held open until the job has seen it.
            tokio::time::sleep(Duration::from_secs(20)).await;
        });
        let begun = Instant::now();
        let (end, seen) = run_seen(&losing(&plugin), stopped, None).await;
        assert_eq!(end, JobEnd::stopped(), "{}", seen.all());
        assert!(begun.elapsed() < DIAG_WITHIN, "{:?}", begun.elapsed());
        let mut run = losing(&plugin);
        run.asked.timeout_s = Some(6);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.reason.as_deref(), end.timed_out), (Some("the sandbox lost the command (it restarted, or its files were removed)"), false), "{}", seen.all());
        said_gone(&seen, "lost", &end);
    }

    /// A job's `pull`, run against `plugin` with its archive kept beside it.
    fn pulling(plugin: &Path, command: &str, paths: &[&str]) -> JobRun {
        let asked = pill_proto::JobSandbox { pull: Some(pill_proto::sandbox_jobs::JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: None }), ..pill_proto::JobSandbox::default() };
        let mut run = job_run(plugin, command, asked);
        run.pull_to = Some(plugin.parent().unwrap().join(format!("{}.pull.tgz", run.job)));
        run
    }

    /// The names a gzipped tar holds, each with its mode, sorted.
    fn held(archive: &Path) -> Vec<(String, u32, Vec<u8>)> {
        use std::io::Read;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(archive).unwrap()));
        let mut all: Vec<(String, u32, Vec<u8>)> = tar
            .entries()
            .unwrap()
            .map(|e| {
                let mut e = e.unwrap();
                let name = e.path().unwrap().to_string_lossy().into_owned();
                let mode = e.header().mode().unwrap();
                let mut body = Vec::new();
                e.read_to_end(&mut body).unwrap();
                (name, mode, body)
            })
            .filter(|(name, _, _)| !name.ends_with('/'))
            .collect();
        all.sort();
        all
    }

    #[cfg(unix)]
    /// What a job made is brought back once it exits 0, before its sandbox
    /// is destroyed: its regular files under the paths named, never a link
    /// (inside or out), checked whole; made again by the hub as it hands it
    /// on, with plain modes and no owner. Nothing of the pack is left in
    /// the sandbox.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_job_made_is_brought_back_checked_and_made_again_before_its_sandbox_goes() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let command = "mkdir -p out/deep bin && echo hi > out/a.txt && echo deep > out/deep/b.txt && printf '#!/bin/sh\\n' > bin/app && chmod 755 bin/app && ln -s /etc/passwd out/passwd && ln -s .. out/up && echo no > other.txt";
        let run = pulling(&plugin, command, &["out", "bin/app"]);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?} {}", seen.all());
        // Stage 1 alone (its sandbox to the hub's disk): never said as brought
        // back, which only its delivery to the thread's machine says.
        let err = seen.text(Stderr);
        assert!(err.contains("sandbox: fetched out, bin/app (") && err.contains(" MiB) from ") && !err.contains(" MB)"), "{}", seen.all());
        assert!(seen.text(Stderr).contains(" to the hub\n") && !seen.text(Stderr).contains("brought back"), "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(lines(&dir.0.join("destroyed")), made, "destroyed once brought back");
        let pulled = run.pull_to.clone().unwrap();
        let names: Vec<String> = held(&pulled).into_iter().map(|(name, _, _)| name.trim_start_matches("./").to_owned()).collect();
        assert_eq!(names, ["bin/app", "out/a.txt", "out/deep/b.txt"], "links and what was not named stay behind");
        // Made again: plain modes, the same files.
        let again = dir.0.join("again.tgz");
        let remade = remake_pulled(&pulled, &again, None, || false).unwrap();
        assert_eq!((remade.files, remade.unpacked), (3, 3 + 5 + 10));
        let modes: Vec<(String, u32)> = held(&again).into_iter().map(|(n, m, _)| (n, m)).collect();
        assert_eq!(modes, [("bin/app".to_owned(), 0o755), ("out/a.txt".into(), 0o644), ("out/deep/b.txt".into(), 0o644)]);
        assert_eq!(remade.size, std::fs::metadata(&again).unwrap().len());
        let sha = hex(&<sha2::Sha256 as sha2::Digest>::digest(std::fs::read(&again).unwrap()));
        assert_eq!(remade.sha, sha);
    }

    #[cfg(unix)]
    /// A pull that cannot be done fails the job, though its command exited
    /// 0: a path not there, or one reached through a link out of the work
    /// folder. The sandbox is destroyed all the same, and nothing is kept
    /// on the hub.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pull_that_cannot_be_done_fails_the_job_and_leaves_nothing() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let outside = dir.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "s").unwrap();
        for (command, paths, said) in [
            ("true", vec!["missing"], "missing is not there"),
            (&*format!("ln -s {} link", outside.display()), vec!["link/secret.txt"], "is outside the work folder"),
            (&*format!("ln -s {} link", outside.display()), vec!["link"], "is a link"),
            ("true", vec!["../x"], "not inside the work folder"),
        ] {
            let run = pulling(&plugin, command, &paths);
            let (end, seen) = run_seen(&run, no_stop(), None).await;
            assert_eq!(end.state, JobState::Failed, "{paths:?}: {}", seen.all());
            let why = end.reason.clone().unwrap_or_default();
            assert!(why.starts_with("It exited 0, and its files could not be brought back: ") && why.contains(said), "{paths:?}: {why}");
            assert!(!run.pull_to.as_ref().unwrap().exists(), "{paths:?}: nothing kept on the hub");
        }
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
        // A command that failed brings nothing back, and is not asked to.
        let run = pulling(&plugin, "echo x > out.txt; exit 3", &["out.txt"]);
        let (end, _) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.exit_code), (JobState::Failed, Some(3)));
        assert!(!run.pull_to.as_ref().unwrap().exists());
    }

    #[cfg(unix)]
    /// A provider that cuts large answers: the pull reads in smaller
    /// pieces until they come back whole, and the archive is whole.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pull_reads_in_smaller_pieces_where_its_provider_cuts_answers() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("cut-looks"), "40000").unwrap();
        let run = pulling(&plugin, "head -c 300000 /dev/urandom > blob.bin", &["blob.bin"]);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{end:?} {}", seen.all());
        let held = held(run.pull_to.as_ref().unwrap());
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].2.len(), 300_000);
    }

    /// A gzipped tar of `entries` (name, kind, body), made as anyone could
    /// make it, names unchecked.
    fn crafted(at: &Path, entries: &[(&str, tar::EntryType, &[u8])]) {
        let mut b = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(at).unwrap(), flate2::Compression::fast()));
        for (name, kind, body) in entries {
            let mut h = tar::Header::new_old();
            {
                let raw = h.as_old_mut();
                raw.name[..name.len()].copy_from_slice(name.as_bytes());
            }
            h.set_entry_type(*kind);
            h.set_size(body.len() as u64);
            h.set_mode(0o4755);
            if kind.is_symlink() || kind.is_hard_link() {
                h.set_link_name("/etc/passwd").unwrap();
            }
            h.set_cksum();
            b.append(&h, *body).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }

    /// The hub hands a thread's machine regular files alone, by names that
    /// stay where they land and that a save could write: an archive with
    /// anything else is refused whole, however it was made.
    #[test]
    fn a_pulled_archive_with_anything_but_plain_files_is_refused_whole() {
        let dir = tempdir::Dir::new("pull-remake");
        let (from, to) = (dir.0.join("in.tgz"), dir.0.join("out.tgz"));
        use tar::EntryType as E;
        crafted(&from, &[("./ok/a.txt", E::Regular, b"a"), ("ok/", E::Directory, b""), ("run.sh", E::Regular, b"x")]);
        let fine = remake_pulled(&from, &to, None, || false).unwrap();
        assert_eq!((fine.files, fine.unpacked), (2, 2));
        let modes: Vec<(String, u32)> = held(&to).into_iter().map(|(n, m, _)| (n, m)).collect();
        assert_eq!(modes, [("ok/a.txt".to_owned(), 0o755), ("run.sh".into(), 0o755)], "no set-user-id bit is handed on");
        for (name, kind, said) in [
            ("ok/link", E::Symlink, "is not a file"),
            ("ok/hard", E::Link, "is not a file"),
            ("dev", E::Char, "is not a file"),
            ("fifo", E::Fifo, "is not a file"),
            ("../escape.txt", E::Regular, "is not a name"),
            ("ok/../../escape.txt", E::Regular, "is not a name"),
            ("/etc/cron.d/x", E::Regular, "is not a name"),
            ("a\nb", E::Regular, "is not a name"),
            ("a\\b", E::Regular, "is not a name"),
            ("..\\escape.txt", E::Regular, "is not a name"),
            ("ok\\..\\..\\escape.txt", E::Regular, "is not a name"),
            ("\\\\host\\share\\x", E::Regular, "is not a name"),
            ("C:\\x", E::Regular, "is not a name"),
            ("repo\\.git\\config", E::Regular, "is not a name"),
            ("//host/share/x", E::Regular, "is not a name"),
            ("C:/x", E::Regular, "is not a name"),
            ("C:x", E::Regular, "is not a name"),
            ("file.txt:stream", E::Regular, "is not a name"),
            ("file.txt::$DATA", E::Regular, "is not a name"),
            ("ok/what?.txt", E::Regular, "is not a name"),
            (".git./hooks/pre-commit", E::Regular, "is not a name"),
            (".git /hooks/pre-commit", E::Regular, "is not a name"),
            (".bashrc.", E::Regular, "is not a name"),
            ("dir./a.txt", E::Regular, "is not a name"),
            ("file ", E::Regular, "is not a name"),
            ("NUL.txt", E::Regular, "is not a name"),
            ("sub/aux.rs", E::Regular, "is not a name"),
            (".git/hooks/pre-commit", E::Regular, "never written"),
            ("repo/.git/config", E::Regular, "never written"),
            (".ssh/authorized_keys", E::Regular, "never written"),
            ("home/.bashrc", E::Regular, "never written"),
            (".zshrc", E::Regular, "never written"),
        ] {
            crafted(&from, &[("ok/a.txt", E::Regular, b"a"), (name, kind, b"")]);
            let why = remake_pulled(&from, &to, None, || false).unwrap_err();
            assert!(why.contains(said), "{name:?}: {why}");
        }
        crafted(&from, &[("./logs/10:30.log", E::Regular, b"x")]);
        assert_eq!(
            remake_pulled(&from, &to, None, || false).unwrap_err(),
            "`./logs/10:30.log` is not a name a file brought back may have: it is not a name every machine can hold: a `:` names a drive or a file's hidden stream on Windows"
        );
        crafted(&from, &[("a.txt", E::Regular, b"a"), ("./a.txt", E::Regular, b"b")]);
        assert!(remake_pulled(&from, &to, None, || false).unwrap_err().contains("twice"));
        std::fs::write(&from, b"not gzip at all").unwrap();
        assert!(remake_pulled(&from, &to, None, || false).is_err());
    }

    /// A name in a pulled archive is one Windows reads as written, on a hub
    /// of any system; what is fine everywhere is kept as it was.
    #[test]
    fn a_pulled_name_is_one_every_system_reads_the_same() {
        for (name, kept) in [("./ok/a.txt", "ok/a.txt"), ("ok/a.txt", "ok/a.txt"), ("run.sh", "run.sh"), ("dist/", "dist"), ("a..b/c", "a..b/c"), (".hidden", ".hidden"), ("COM10/console.txt", "COM10/console.txt")] {
            assert_eq!(pulled_name(Path::new(name)).as_deref(), Ok(kept), "{name:?}");
        }
        for name in [
            "a:b", "C:/x", "C:x", "file.txt:stream", "file.txt::$DATA", "a*", "a?", "a\"b", "a<b", "a>b", "a|b", "a\\b", ".git./hooks/pre-commit", ".bashrc.", "dir./a.txt", "dir /a.txt", "file.", "file ", "...", ". ", "CON", "con", "NUL.txt", "sub/aux.rs", "COM0", "LPT9.log",
            "COM¹.txt", "CONIN$", "CONOUT$.bin", "prn .doc", "./nul",
        ] {
            assert!(pulled_name(Path::new(name)).is_err(), "{name:?}");
        }
        // Why, once, for a name a command may well give a file.
        for (name, why) in [
            ("logs/10:30.log", "it is not a name every machine can hold: a `:` names a drive or a file's hidden stream on Windows"),
            ("src/aux.rs", "it is not a name every machine can hold: a part of it is the name of a device on Windows"),
            ("-rf", "it starts with `-`: a pulled path is never read as an option"),
            ("a\\b", "it holds a backslash"),
            ("a\nb", "it holds a control character"),
            ("../x", "it is not inside the folder it was packed in"),
        ] {
            assert_eq!(pulled_name(Path::new(name)).unwrap_err(), why, "{name:?}");
        }
    }

    /// The names a pull takes are the ones the node's own walk takes on
    /// Windows (`check_windows_name`): pill-proto does not depend on
    /// pill-platform, so it says the rule itself, and the two are held
    /// together here.
    #[test]
    fn a_pulled_part_is_refused_just_where_windows_names_are() {
        use pill_platform::sealed_root::check_windows_name;
        let mut stems: Vec<String> = ["a", ".hidden", ".git", "a b", "名前", "CON", "con", "PRN", "Aux", "nul", "CONIN$", "conout$", "CONIN", "console", "xcon", "COM", "LPT", "COM10", "COMx", "COM⁴", "nul-ish", "aux_"].map(String::from).to_vec();
        for head in ["COM", "com", "LPT", "Lpt"] {
            stems.extend(('0'..='9').chain(['¹', '²', '³']).map(|digit| format!("{head}{digit}")));
        }
        let tails = ["", ".", " ", "..", ". ", " .", ".txt", " .txt", ".tar.gz", ".txt.", "  .x", ":", ":stream", "::$DATA", "*", "?", "\"", "<", ">", "|", "\\", "\\b", "..b", "-", "~1"];
        let (mut taken, mut refused) = (0, 0);
        for part in stems.iter().flat_map(|stem| tails.iter().map(move |tail| format!("{stem}{tail}"))).chain(["...", ".. ", ". ", " ", ":", "...a", " a"].map(String::from)) {
            let ours = pill_proto::sandbox_jobs::pull_path_ok(&format!("sub/{part}/x"));
            let windows = check_windows_name(std::ffi::OsStr::new(&part));
            assert_eq!(ours.is_ok(), windows.is_ok(), "{part:?}: {ours:?}, {windows:?}");
            if ours.is_ok() { taken += 1 } else { refused += 1 }
        }
        assert!(taken > 50 && refused > 500, "both answers are asked for: {taken} taken, {refused} refused");
    }

    /// A gzipped tar of raw entries: each a header as given (its size
    /// field as said, whatever the body), then the body padded to a block.
    fn raw_tar(at: &Path, entries: &[(tar::EntryType, &str, u64, &[u8])]) {
        use std::io::Write;
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(at).unwrap(), flate2::Compression::fast());
        for (kind, name, said, body) in entries {
            let mut h = tar::Header::new_gnu();
            h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_entry_type(*kind);
            h.set_size(*said);
            h.set_mode(0o644);
            h.set_cksum();
            gz.write_all(h.as_bytes()).unwrap();
            gz.write_all(body).unwrap();
            let pad = (512 - body.len() % 512) % 512;
            gz.write_all(&vec![0u8; pad]).unwrap();
        }
        gz.write_all(&[0u8; 1024]).unwrap();
        gz.finish().unwrap();
    }

    /// A PAX record, `<len> <key>=<value>\n`, its length its own.
    fn pax(key: &str, value: &str) -> Vec<u8> {
        let rest = format!(" {key}={value}\n");
        let mut len = rest.len() + 1;
        while format!("{len}{rest}").len() != len {
            len += 1;
        }
        format!("{len}{rest}").into_bytes()
    }

    /// P1-2: no header in a pulled archive makes the hub hold more than a
    /// few KiB, whatever size it says; what it decompresses to is bounded
    /// however it was made (a body skipped counts too); a stop ends it.
    #[test]
    fn a_pulled_archive_is_bounded_whatever_its_headers_say() {
        use tar::EntryType as E;
        let dir = tempdir::Dir::new("pull-bounded");
        let (from, to) = (dir.0.join("in.tgz"), dir.0.join("out.tgz"));
        // A long name or an extended header saying 32 GiB: refused before
        // anything of it is read.
        for kind in [E::GNULongName, E::XHeader, E::XGlobalHeader] {
            raw_tar(&from, &[(kind, "././@LongLink", 32 << 30, b"x"), (E::Regular, "a.txt", 1, b"a")]);
            let why = remake_pulled(&from, &to, None, || false).unwrap_err();
            assert!(why.contains("past the 8192 one may be"), "{kind:?}: {why}");
        }
        raw_tar(&from, &[(E::GNULongLink, "././@LongLink", 4, b"/etc"), (E::Regular, "a.txt", 1, b"a")]);
        assert!(remake_pulled(&from, &to, None, || false).unwrap_err().contains("names a link"));
        // A PAX `path` names the file after it; a PAX `size` is refused.
        let long = format!("{}/file.txt", "d".repeat(150));
        raw_tar(&from, &[(E::XHeader, "PaxHeader", pax("path", &long).len() as u64, &pax("path", &long)), (E::Regular, "short", 1, b"a")]);
        let made = remake_pulled(&from, &to, None, || false).unwrap();
        assert_eq!(made.files, 1);
        assert_eq!(held(&to)[0].0, long);
        raw_tar(&from, &[(E::XHeader, "PaxHeader", pax("size", "99").len() as u64, &pax("size", "99")), (E::Regular, "short", 1, b"a")]);
        assert!(remake_pulled(&from, &to, None, || false).unwrap_err().contains("sets `size`"));
        // A folder's body of 8 MiB, skipped, over a budget of 1 MiB and its
        // headers' room: counted, and refused.
        let zeros = vec![0u8; 8 << 20];
        raw_tar(&from, &[(E::Directory, "bomb/", zeros.len() as u64, &zeros), (E::Regular, "a.txt", 1, b"a")]);
        let why = remake_pulled_within(&from, &to, None, 1 << 20, 1, || false).unwrap_err();
        assert!(why.contains("decompresses past"), "{why}");
        // Stopped: it ends at once.
        raw_tar(&from, &[(E::Regular, "a.txt", 1, b"a")]);
        assert_eq!(remake_pulled(&from, &to, None, || true).unwrap_err(), PULL_STOPPED);
    }

    /// P1-1: where the folder it lands in is named, each file is held to
    /// what is never written as it would land there (`dest/<name>`).
    #[test]
    fn a_pulled_file_is_never_written_where_it_would_land_in_a_folder_refused() {
        use tar::EntryType as E;
        let dir = tempdir::Dir::new("pull-dest");
        let (from, to) = (dir.0.join("in.tgz"), dir.0.join("out.tgz"));
        crafted(&from, &[("config", E::Regular, b"[core]")]);
        assert!(remake_pulled(&from, &to, Some("/srv/work/app"), || false).is_ok());
        for dest in ["/srv/repo/.git", "/home/ana/Library/LaunchAgents", "/opt/homebrew/bin", "/home/ana/.ssh"] {
            let why = remake_pulled(&from, &to, Some(dest), || false).unwrap_err();
            assert!(why.contains("is never written"), "{dest}: {why}");
        }
    }

    /// A pull landing in a thread's own folder in Pill's state itself hands
    /// on its regular files, and still refuses a secret, a shell's startup
    /// file or a hook in it.
    #[test]
    fn a_pulled_file_lands_in_its_threads_own_folder_itself_but_never_a_secret() {
        use tar::EntryType as E;
        let dir = tempdir::Dir::new("pull-own-root");
        let (from, to) = (dir.0.join("in.tgz"), dir.0.join("out.tgz"));
        let own = "/Users/ana/.pill/node/threads/thr_01JD0000000000000000000001";
        for dest in [own.to_owned(), format!("{own}/")] {
            crafted(&from, &[("still1.png", E::Regular, b"png"), ("sub/meta.json", E::Regular, b"{}")]);
            let made = remake_pulled(&from, &to, Some(&dest), || false).unwrap();
            assert_eq!(made.files, 2, "{dest}");
            for name in [".ssh/id_ed25519", ".bashrc", ".git/hooks/pre-commit"] {
                crafted(&from, &[("still1.png", E::Regular, b"png"), (name, E::Regular, b"x")]);
                let why = remake_pulled(&from, &to, Some(&dest), || false).unwrap_err();
                assert!(why.contains("is never written"), "{dest} {name}: {why}");
            }
        }
    }

    /// What a kept sandbox's job says of how it is ended: nothing where
    /// its provider gives it a time to live; else `sandbox.stop` only where
    /// the provider offers stopping, and destroying it at the provider
    /// either way; a sandbox it did not make, nothing.
    #[test]
    fn a_kept_sandbox_says_how_it_is_ended_as_its_provider_allows() {
        let kept = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        let mut run = job_run(Path::new("/opt/pill-sandbox-mock"), "true", kept);
        assert_eq!(kept_line(&run, "sb-1", true), "kept sb-1; Mock sets it no time to live, so it runs until it is destroyed at Mock");
        run.stop_action = true;
        assert_eq!(kept_line(&run, "sb-1", true), "kept sb-1; Mock sets it no time to live, so it runs until it is stopped (`sandbox.stop`) or destroyed at Mock");
        assert_eq!(kept_line(&run, "sb-1", false), "kept sb-1");
        run.create = vec!["ttl".into()];
        assert_eq!(kept_line(&run, "sb-1", true), "kept sb-1");
    }

    #[cfg(unix)]
    /// A kept sandbox is the member's once its job's end is recorded: noted
    /// as kept until then, it is let go of then, so a hub restart never
    /// destroys it; one named is never made nor destroyed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_or_named_sandbox_is_never_destroyed_even_across_a_restart() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let kept = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        let run = job_run(&plugin, "echo made > here.txt", kept);
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert!(seen.text(Stderr).contains(&format!("sandbox: kept {}; Mock sets it no time to live, so it runs until it is destroyed at Mock\n", made[0])), "{}", seen.all());
        assert!(lines(&dir.0.join("destroyed")).is_empty());
        assert!(!Path::new(&run.dir()).exists(), "its files in the sandbox are cleared");
        // Noted as kept, until its runner records its end.
        assert_eq!(ledger.all().iter().map(|l| (l.sandbox.clone(), l.kept, l.doomed)).collect::<Vec<_>>(), [(made[0].clone(), true, false)]);
        ledger.forget_kept(&run.job);
        assert!(ledger.all().is_empty(), "a kept sandbox is the member's once its end is recorded");
        // The hub starts again: nothing of it is destroyed.
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        destroy_leftovers(&Sandboxes::new(keys), &[mock_provider(&plugin)], &ledger, false).await;
        assert!(lines(&dir.0.join("destroyed")).is_empty());
        // Run again in it, by its id: nothing is made or destroyed.
        let named = pill_proto::JobSandbox { sandbox: Some(made[0].clone()), ..pill_proto::JobSandbox::default() };
        let (end, seen) = run_seen(&job_run(&plugin, "cat here.txt", named), no_stop(), Some(&ledger)).await;
        assert_eq!((end.state, seen.text(Stdout).as_str()), (JobState::Done, "made\n"), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("made")).len(), 1);
        assert!(lines(&dir.0.join("destroyed")).is_empty());
    }

    #[cfg(unix)]
    /// P2-1: a hub that restarts while a kept sandbox is still its job's
    /// (its end not yet recorded: handing on what it brought back, say)
    /// destroys it with what every job left, and says it did, so its job
    /// alone is marked destroyed; one already gone counts as destroyed.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_still_its_jobs_at_a_restart_is_destroyed_and_said_so() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let kept = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        let run = job_run(&plugin, "true", kept);
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        ledger.add(Leased { provider: "sbx_01JD0000000000000000000003".into(), sandbox: "sb-gone-already".into(), job: "job_other".into(), doomed: true, kept: false });
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let destroyed = destroy_leftovers(&Sandboxes::new(keys), &[mock_provider(&plugin)], &ledger, false).await;
        let said: Vec<(String, String, bool)> = destroyed.into_iter().map(|l| (l.sandbox, l.job, l.kept)).collect();
        assert!(said.contains(&(made[0].clone(), run.job.clone(), true)), "{said:?}");
        assert!(said.contains(&("sb-gone-already".to_owned(), "job_other".to_owned(), false)), "not there any more: destroyed all the same: {said:?}");
        assert!(lines(&dir.0.join("destroyed")).contains(&made[0]));
        assert!(ledger.all().is_empty());
    }

    fn mock_provider(plugin: &Path) -> SandboxProvider {
        SandboxProvider {
            reach: Default::default(),
            id: pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "Mock".into(),
            kind: SandboxKind::Custom,
            plugin: plugin.to_string_lossy().into_owned(),
            credential: None,
            fields: SandboxFields::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: true,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        }
    }

    /// A plugin that lists its sandboxes (each up 100s) and one warm base,
    /// noting each list it is asked for; with `hold-list` there, its next
    /// list reads its sandboxes, says `listing` and answers once `go-on` is.
    const LISTER: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Lister","fields":{"live_sandboxes":true,"warm_bases":true,"age":true}}' ;;
list)
  echo list >> "$here/listed"
  out=""; for d in "$root"/*; do [ -d "$d" ] || continue; out="$out${out:+,}{\"id\":\"$(basename "$d")\",\"up_s\":100}"; done
  if [ -f "$here/hold-list" ]; then rm -f "$here/hold-list"; : > "$here/listing"; i=0
    while [ ! -f "$here/go-on" ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i + 1)); done; fi
  echo "{\"sandboxes\":[$out]}" ;;
warm) echo warm >> "$here/listed"; echo '{"bases":[{"id":"base-1","name":"base","state":"ready","up_s":100}]}' ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

    fn lister(dir: &Path, plugin: &Path) -> (Sandboxes, SandboxProvider, SandboxesList) {
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let mut provider = mock_provider(plugin);
        provider.fields = SandboxFields { live_sandboxes: true, warm_bases: true, age: true, ..SandboxFields::default() };
        let live = SandboxesList { provider: Some(provider.id.clone()), list: SandboxList::Live, q: None, project: None, page: 1, per_page: None };
        (Sandboxes::new(keys), provider, live)
    }

    fn ids(page: &Value) -> Vec<String> {
        page["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn only_a_whole_up_s_is_grown() {
        let mut items = vec![json!({ "id": "a", "up_s": 5 }), json!({ "id": "b" }), json!({ "id": "c", "up_s": -1 }), json!({ "id": "d", "up_s": 1.5 }), json!({ "id": "e", "up_s": "5" }), json!("f"), json!({ "id": "g", "up_s": u64::MAX })];
        let before = items.clone();
        advance_up_s(&mut items, 0);
        assert_eq!(items, before);
        advance_up_s(&mut items, 7);
        assert_eq!(items[0]["up_s"], 12);
        assert_eq!(items[1..6], before[1..6]);
        assert_eq!(items[6]["up_s"], u64::MAX);
    }

    #[cfg(unix)]
    /// A list read again while it is fresh is never asked of the plugin,
    /// and each live sandbox's `up_s` has grown by the time since; a warm
    /// base's is left as read.
    #[tokio::test]
    async fn a_fresh_list_read_again_grows_each_live_sandboxes_up_s_without_asking_again() {
        let (dir, plugin) = script("pill-sandbox-lister", LISTER);
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-a")).unwrap();
        let (sandboxes, provider, live) = lister(&dir.0, &plugin);
        assert_eq!(sandboxes.list(&provider, &live).await.unwrap()["items"][0]["up_s"], 100);
        assert_eq!(sandboxes.all(&provider, true).await.unwrap()[0]["up_s"], 100);
        assert_eq!(lines(&dir.0.join("listed")), ["list", "warm"]);
        // As if both were read 4s ago, still within LIST_FRESH.
        let ago = Instant::now().checked_sub(Duration::from_secs(4)).unwrap();
        for (at, _) in sandboxes.lists.lock().unwrap().entries.values_mut() {
            *at = ago;
        }
        let up = sandboxes.list(&provider, &live).await.unwrap()["items"][0]["up_s"].as_u64().unwrap();
        assert!((104..110).contains(&up), "grown by the time since it was read: {up}");
        let (members, _) = sandboxes.member_items(&provider).await.unwrap();
        assert!(members[0]["up_s"].as_u64().unwrap() >= 104, "{members:?}");
        assert_eq!(sandboxes.all(&provider, true).await.unwrap()[0]["up_s"], 100, "a warm base's is left as read");
        assert_eq!(lines(&dir.0.join("listed")), ["list", "warm"], "never asked again while fresh");
        // The cache itself still holds what was read.
        let lists = sandboxes.lists.lock().unwrap();
        assert_eq!(lists.entries[&(provider.id.to_string(), false)].1[0]["up_s"], 100);
    }

    #[cfg(unix)]
    /// A list read begun before its provider's lists were forgotten (a
    /// sandbox made or destroyed meanwhile) answers its caller but is never
    /// kept: the next list asks the plugin again and sees the change.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_list_read_while_its_provider_was_forgotten_is_never_kept() {
        let (dir, plugin) = script("pill-sandbox-lister", LISTER);
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-a")).unwrap();
        let (sandboxes, provider, live) = lister(&dir.0, &plugin);
        let sandboxes = Arc::new(sandboxes);
        std::fs::write(dir.0.join("hold-list"), "").unwrap();
        let first = {
            let (sandboxes, provider, live) = (sandboxes.clone(), provider.clone(), live.clone());
            tokio::spawn(async move { sandboxes.list(&provider, &live).await })
        };
        let listing = dir.0.join("listing");
        until_true(|| listing.exists()).await;
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-b")).unwrap();
        sandboxes.forget_lists(&provider);
        std::fs::write(dir.0.join("go-on"), "").unwrap();
        let stale = first.await.unwrap().unwrap();
        assert_eq!(ids(&stale), ["sb-a"], "its caller still has what it read");
        assert!(sandboxes.lists.lock().unwrap().entries.is_empty(), "never kept");
        let fresh = sandboxes.list(&provider, &live).await.unwrap();
        assert_eq!(ids(&fresh), ["sb-a", "sb-b"]);
        assert_eq!(lines(&dir.0.join("listed")), ["list", "list"]);
        // A read begun after the forget is kept again.
        sandboxes.list(&provider, &live).await.unwrap();
        assert_eq!(lines(&dir.0.join("listed")).len(), 2);
    }

    /// `#27644` P2-1: a sandbox plugin attached by hand never takes pill's
    /// own id (`dev.pill`, `dev.pill.*`): refused at its manifest, before
    /// its program is run; anyone else's id passes that check.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_plugin_attached_by_hand_never_takes_pill_s_own_id() {
        for (id, reserved) in [("dev.pill.custom", true), ("dev.pill", true), ("dev.example.custom", false)] {
            let dir = tempdir::Dir::new("reserved");
            let plugin = dir.0.join("plugin");
            std::fs::create_dir_all(&plugin).unwrap();
            let manifest = json!({ "id": id, "name": "Custom", "version": "1.0.0", "kind": "sandbox", "run": { "command": "./pill-no-such-provider" } });
            std::fs::write(plugin.join(pill_plugin::manifest::FILE), manifest.to_string()).unwrap();
            let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
            let (v, found) = Sandboxes::new(keys).validate(&plugin.display().to_string(), None).await;
            assert!(!v.ok && found.is_none(), "{id}: no program to run either way");
            let checked = v.checks.iter().find(|c| c.name == "manifest").expect("its manifest is checked");
            assert_eq!(checked.detail.contains(&pill_proto::integrations_exec::reserved_id_refused()), reserved, "{id}: {}", checked.detail);
            assert_eq!(checked.ok, !reserved, "{id}: {}", checked.detail);
        }
    }

    #[cfg(unix)]
    /// A sandbox looked for by its id is read off the kept list when it is
    /// there; one that is not has the provider asked again once per
    /// [`LIST_FRESH`], however many are looked for, and never twice for one
    /// look.
    #[tokio::test]
    async fn a_sandbox_looked_for_and_not_listed_has_the_list_read_again_once() {
        let (dir, plugin) = script("pill-sandbox-lister", LISTER);
        let made = |id: &str| std::fs::create_dir_all(dir.0.join("boxes").join(id)).unwrap();
        made("sb-a");
        let (sandboxes, provider, live) = lister(&dir.0, &plugin);
        let listed = || lines(&dir.0.join("listed")).len();
        let found = |item: Option<Value>| item.map(|i| i["id"].as_str().unwrap().to_owned());
        // None kept: read now, and not again for one it does not show.
        assert_eq!(sandboxes.member_item_for_lookup(&provider, "sb-none").await.unwrap(), None);
        assert_eq!(listed(), 1);
        assert_eq!(found(sandboxes.member_item_for_lookup(&provider, "sb-a").await.unwrap()).as_deref(), Some("sb-a"));
        assert_eq!(listed(), 1, "read off the kept list");
        // Made since: found by the one read again.
        made("sb-b");
        assert_eq!(found(sandboxes.member_item_for_lookup(&provider, "sb-b").await.unwrap()).as_deref(), Some("sb-b"));
        assert_eq!(listed(), 2);
        for n in 0..5 {
            assert_eq!(sandboxes.member_item_for_lookup(&provider, &format!("sb-none-{n}")).await.unwrap(), None);
        }
        assert_eq!(listed(), 2, "not one read each");
        // Its lists forgotten (this hub made or destroyed one): read now,
        // and once more, so one left since is found all the same.
        sandboxes.forget_lists(&provider);
        assert_eq!(sandboxes.member_item_for_lookup(&provider, "sb-none").await.unwrap(), None);
        assert_eq!(listed(), 3);
        made("sb-c");
        assert_eq!(found(sandboxes.member_item_for_lookup(&provider, "sb-c").await.unwrap()).as_deref(), Some("sb-c"));
        for _ in 0..5 {
            assert_eq!(sandboxes.member_item_for_lookup(&provider, "sb-none").await.unwrap(), None);
        }
        assert_eq!(listed(), 4);
        // As if the last read again was longer ago than that.
        let ago = Instant::now().checked_sub(LIST_FRESH).unwrap();
        sandboxes.lists.lock().unwrap().last_miss_refresh.insert(provider.id.to_string(), ago);
        for _ in 0..5 {
            assert_eq!(sandboxes.member_item_for_lookup(&provider, "sb-none").await.unwrap(), None);
        }
        assert_eq!(listed(), 5);
        // A provider that lists none is never asked.
        let blind = SandboxProvider { fields: SandboxFields::default(), ..provider.clone() };
        assert_eq!(sandboxes.member_item_for_lookup(&blind, "sb-a").await.unwrap(), None);
        assert_eq!((listed(), sandboxes.list(&provider, &live).await.unwrap()["total"].as_u64()), (5, Some(3)));
    }

    /// Whoever waits for a sandbox to be doomed is told of each newly noted
    /// so, however it is noted, and even if it was before they waited; never
    /// of one doomed already, nor of any other note.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_ledger_tells_of_each_sandbox_newly_doomed() {
        let (dir, _) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let told = || async { tokio::time::timeout(Duration::from_millis(20), ledger.doomed_added()).await.is_ok() };
        let leased = |sandbox: &str, doomed: bool| Leased { provider: "sbx_1".into(), sandbox: sandbox.into(), job: "job_1".into(), doomed, kept: false };
        ledger.add(leased("sb-a", false));
        ledger.keep("sbx_1", "sb-a");
        assert!(!told().await);
        ledger.doom("sbx_1", "sb-a");
        assert!(told().await && !told().await, "once");
        ledger.doom("sbx_1", "sb-a");
        ledger.doom("sbx_1", "sb-none");
        assert!(!told().await, "doomed already, or not noted");
        ledger.add(leased("sb-b", true));
        assert!(told().await);
        ledger.remove("sbx_1", "sb-b");
        assert!(!told().await);
    }

    #[cfg(unix)]
    /// At a start every noted sandbox is destroyed; while the hub runs, only
    /// those whose destroy failed are, and never one a job still runs in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sandboxes_jobs_left_are_destroyed_and_a_running_ones_only_at_a_start() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        for id in ["sb-running", "sb-doomed"] {
            std::fs::create_dir_all(dir.0.join("boxes").join(id)).unwrap();
        }
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let provider = mock_provider(&plugin);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let leased = |sandbox: &str, doomed: bool| Leased { provider: provider.id.to_string(), sandbox: sandbox.into(), job: "job_1".into(), doomed, kept: false };
        ledger.add(leased("sb-running", false));
        ledger.add(leased("sb-doomed", false));
        ledger.doom(&provider.id.to_string(), "sb-doomed");
        ledger.add(Leased { provider: "sbx_01JD0000000000000000000099".into(), sandbox: "sb-orphan".into(), job: "job_2".into(), doomed: true, kept: false });
        let sandboxes = Sandboxes::new(keys);
        destroy_leftovers(&sandboxes, std::slice::from_ref(&provider), &ledger, true).await;
        assert_eq!(lines(&dir.0.join("destroyed")), ["sb-doomed"]);
        assert_eq!(ledger.all(), [leased("sb-running", false)], "one whose provider is gone is let go; one running is kept");
        destroy_leftovers(&sandboxes, &[provider], &ledger, false).await;
        assert_eq!(lines(&dir.0.join("destroyed")), ["sb-doomed", "sb-running"]);
        assert!(ledger.all().is_empty());
    }

    /// A pack sends what Git keeps in a repository, all but `.git`, `target`
    /// and `node_modules` elsewhere, never what holds secrets, and says the
    /// archive's size and hash; a folder not there exits 3.
    #[test]
    fn a_folder_is_packed_as_git_keeps_it_without_its_secrets() {
        let dir = tempdir::Dir::new("pack");
        let thread = dir.0.join("thread");
        std::fs::create_dir_all(&thread).unwrap();
        let plain = dir.0.join("plain");
        for f in ["src/lib.rs", "target/debug/big", "node_modules/x/index.js", ".git/HEAD", "README.md", "-dash.txt", ".ssh/id_ed25519", "deep/.config/gh/hosts.yml", "deep/.config/other.toml", ".aws/credentials"] {
            std::fs::create_dir_all(plain.join(f).parent().unwrap()).unwrap();
            std::fs::write(plain.join(f), "x").unwrap();
        }
        let node = dir.0.join("node");
        let (code, said, err) = pack(&thread, Some(&plain.to_string_lossy()), &dir.0, &node);
        let (size, sha, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        assert_eq!(PathBuf::from(&archive), node_folders(&node).1.join("sandbox-test.tgz"));
        assert!(!thread.join(".pill").exists(), "nothing is written in the folder it runs in");
        assert_eq!((size, sha), (std::fs::metadata(&archive).unwrap().len(), sha256_hex(&archive)));
        assert_eq!(names_in(&archive), ["-dash.txt", "README.md", "deep/.config/other.toml", "src/lib.rs"]);
        if on_path("git").is_some() {
            let repo = dir.0.join("repo");
            for f in ["src/main.rs", "target/out", "notes/new.md", ".gitignore", ".ssh/key"] {
                std::fs::create_dir_all(repo.join(f).parent().unwrap()).unwrap();
                std::fs::write(repo.join(f), if f == ".gitignore" { "target/\n" } else { "x" }).unwrap();
            }
            let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success());
            git(&["init", "-q"]);
            git(&["add", "src/main.rs", ".gitignore"]);
            std::fs::write(repo.join("gone.txt"), "x").unwrap();
            git(&["add", "gone.txt"]);
            std::fs::remove_file(repo.join("gone.txt")).unwrap();
            let (code, said, err) = pack(&thread, Some(&repo.to_string_lossy()), &dir.0, &node);
            let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
            assert_eq!(names_in(&archive), [".gitignore", "notes/new.md", "src/main.rs"], "a tracked file gone since is left out, never a failure");
        }
        let (code, said, _) = pack(&thread, Some(&dir.0.join("nowhere").to_string_lossy()), &dir.0, &node);
        assert_eq!((code, said), (Some(pill_proto::sandbox_jobs::PACK_NO_FOLDER), None));
    }

    #[cfg(unix)]
    /// A folder that, links followed, is a whole machine, home or system
    /// folder, holds the home folder, or holds keys or pill's own state, is
    /// never packed; the thread's own folder inside pill's state is its own
    /// to send, and no other thread's is.
    #[test]
    fn a_folder_that_is_too_broad_or_holds_secrets_is_never_packed() {
        let dir = tempdir::Dir::new("pack-refused");
        let home = dir.0.join("home");
        let own = home.join(".pill/node/threads/thr_01JD0000000000000000000009");
        std::fs::create_dir_all(own.join("out")).unwrap();
        std::fs::write(own.join("out/plan.md"), "x").unwrap();
        std::fs::create_dir_all(home.join(".pill/node/keys")).unwrap();
        std::fs::create_dir_all(home.join("work/.ssh")).unwrap();
        std::fs::create_dir_all(home.join("Library/Keychains")).unwrap();
        std::os::unix::fs::symlink(home.join("work/.ssh"), home.join("innocent")).unwrap();
        // Another thread's own folder, reached through a link.
        let theirs = home.join(".pill/node/threads/thr_01JD0000000000000000000008");
        std::fs::create_dir_all(&theirs).unwrap();
        std::os::unix::fs::symlink(&theirs, dir.0.join("theirs")).unwrap();
        let refused = pill_proto::sandbox_jobs::PACK_REFUSED;
        // The node keeps its data in `~/.pill/node`: `own` is the thread's.
        let node = home.join(".pill/node");
        assert_eq!(node_folders(&node).0, own);
        for folder in [home.clone(), home.join("Library"), home.join("Library/Keychains"), home.join(".pill"), home.join(".pill/node/keys"), home.join("work/.ssh"), home.join("innocent"), PathBuf::from("/"), theirs.clone(), dir.0.join("theirs"), dir.0.clone()] {
            let (code, said, err) = pack(&own, Some(&folder.to_string_lossy()), &home, &node);
            assert_eq!((code, said), (Some(refused), None), "{} was packed: {err}", folder.display());
            assert!(err.contains("the folder"), "{err}");
        }
        // A node keeping its data elsewhere: the home, not its data, is what
        // the folder holds.
        let elsewhere = tempdir::Dir::new("pack-refused-node");
        let (_, _, err) = pack(&own, Some(&dir.0.to_string_lossy()), &home, &elsewhere.0);
        assert!(err.contains("holds the home folder"), "a folder the home is in is never sent: {err}");
        // Its own folder, by default or by name.
        for folder in [None, Some(own.to_string_lossy().into_owned())] {
            let (code, said, err) = pack(&own, folder.as_deref(), &home, &node);
            let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
            assert_eq!(names_in(&archive), ["out/plan.md"], "its own archive is never in it");
        }
    }

    /// Names Git would quote (a quote, a backslash, a tab) are packed as
    /// they are, in a repository or not; a name with a line break in it is
    /// left out, never a failure.
    #[test]
    fn names_with_quotes_backslashes_and_tabs_are_packed_as_they_are() {
        let dir = tempdir::Dir::new("pack-names");
        let thread = dir.0.join("thread");
        std::fs::create_dir_all(&thread).unwrap();
        let odd = ["say \"hi\".txt", "back\\slash.txt", "tab\there.txt", "src/lib.rs"];
        let mut want: Vec<String> = odd.iter().map(|n| (*n).to_owned()).collect();
        want.sort();
        let fill = |at: &Path| {
            for name in odd.iter().chain(&["line\nbreak.txt"]) {
                std::fs::create_dir_all(at.join(name).parent().unwrap()).unwrap();
                std::fs::write(at.join(name), "x").unwrap();
            }
        };
        let plain = dir.0.join("plain");
        fill(&plain);
        let node = dir.0.join("node");
        let (code, said, err) = pack(&thread, Some(&plain.to_string_lossy()), &dir.0, &node);
        let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        assert_eq!(unpacked(&archive), want);
        if on_path("git").is_some() {
            let repo = dir.0.join("repo");
            fill(&repo);
            let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success());
            git(&["init", "-q"]);
            // Some tracked, some new.
            git(&["add", "say \"hi\".txt", "tab\there.txt"]);
            let (code, said, err) = pack(&thread, Some(&repo.to_string_lossy()), &dir.0, &node);
            let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
            assert_eq!(unpacked(&archive), want);
        }
    }

    #[cfg(unix)]
    /// A name holding a line break, in a folder that is no Git repository,
    /// never puts a line in the pack's list that `tar` could take for an
    /// option: `x<LF>-Tl` beside a decoy `-Tl` would have GNU tar read the
    /// file `l` as a second list (naming a file outside the folder), and
    /// `x<LF>-C<LF>up` beside `-C` would have bsdtar change into a link out
    /// of it. The pack succeeds and holds only what is in the folder.
    #[test]
    fn a_line_break_in_a_name_never_becomes_a_tar_option() {
        let dir = tempdir::Dir::new("pack-inject");
        let thread = dir.0.join("thread");
        let outside = dir.0.join("outside");
        for at in [&thread, &outside] {
            std::fs::create_dir_all(at).unwrap();
        }
        std::fs::write(outside.join("secret.txt"), "SECRET").unwrap();
        if cfg!(target_os = "linux") {
            let tar = std::process::Command::new("tar").arg("--version").output().unwrap();
            assert!(String::from_utf8_lossy(&tar.stdout).contains("GNU tar"), "the shape GNU tar would follow is what is checked here");
        }
        // GNU tar's shape: `-T l`, `l` naming a file outside.
        let gnu = dir.0.join("gnu");
        std::fs::create_dir_all(&gnu).unwrap();
        std::fs::write(gnu.join("a.txt"), "x").unwrap();
        std::fs::write(gnu.join("x\n-Tl"), "x").unwrap();
        std::fs::write(gnu.join("-Tl"), "").unwrap();
        std::fs::write(gnu.join("l"), format!("{}\n", outside.join("secret.txt").display())).unwrap();
        // bsdtar's shape: `-C` then `up`, a link out of the folder.
        let bsd = dir.0.join("bsd");
        std::fs::create_dir_all(&bsd).unwrap();
        std::fs::write(bsd.join("a.txt"), "x").unwrap();
        std::fs::write(bsd.join("x\n-C\nup"), "x").unwrap();
        std::fs::write(bsd.join("-C"), "").unwrap();
        std::os::unix::fs::symlink(&outside, bsd.join("up")).unwrap();
        for (folder, want) in [(&gnu, ["-Tl", "a.txt", "l"]), (&bsd, ["-C", "a.txt", "up"])] {
            let (code, said, err) = pack(&thread, Some(&folder.to_string_lossy()), &dir.0.join("home"), &dir.0.join("node"));
            let (_, _, archive) = said.unwrap_or_else(|| panic!("{}: {code:?} {err}", folder.display()));
            assert_eq!(code, Some(0), "{err}");
            let names = unpacked(&archive);
            assert_eq!(names, want, "only what is in {}", folder.display());
            let listed = std::process::Command::new("tar").arg("-tzf").arg(&archive).output().unwrap();
            assert!(!String::from_utf8_lossy(&listed.stdout).contains("secret"), "nothing from outside: {}", String::from_utf8_lossy(&listed.stdout));
        }
    }

    /// Where the node names the thread's own folder in its state, that
    /// folder alone of the node's data is packed (and anything under it, as
    /// its worktree); the node's data itself, a folder holding it, any other
    /// part of it, and anything else under `~/.pill`, even a folder named
    /// for this thread inside another's, is refused.
    #[test]
    fn the_nodes_data_is_never_packed_but_the_threads_own_folder_in_it() {
        let dir = tempdir::Dir::new("pack-data");
        let home = dir.0.join("home");
        let data = dir.0.join("srv/pill-node");
        let state = data.join("threads").join(PACKS_FOR);
        let other = data.join("threads/thr_01JD0000000000000000000008");
        let decoy = home.join(".pill/node/threads/thr_01JD0000000000000000000008/x/threads").join(PACKS_FOR);
        for at in [&home, &state.join("tree"), &other, &data.join("keys"), &decoy] {
            std::fs::create_dir_all(at).unwrap();
        }
        std::fs::write(state.join("tree/main.rs"), "x").unwrap();
        let refused = pill_proto::sandbox_jobs::PACK_REFUSED;
        for folder in [dir.0.join("srv"), data.clone(), data.join("keys"), data.join("threads"), other.clone(), decoy.clone()] {
            let (code, said, err) = pack_with_state(&home, Some(&folder.to_string_lossy()), &home, Some(&state));
            assert_eq!((code, said), (Some(refused), None), "{} was packed: {err}", folder.display());
            assert!(err.contains("holds pill's own state"), "{err}");
        }
        for folder in [state.clone(), state.join("tree")] {
            let (code, said, err) = pack_with_state(&home, Some(&folder.to_string_lossy()), &home, Some(&state));
            let (_, _, archive) = said.unwrap_or_else(|| panic!("{}: {code:?} {err}", folder.display()));
            assert!(unpacked(&archive).contains(&if folder == state { "tree/main.rs".to_owned() } else { "main.rs".to_owned() }));
        }
    }

    /// Where the node gives the thread a folder of its own in its state,
    /// the archive is written there, never in the folder the thread works
    /// in; archives left there for 60 minutes (`PACK_STALE_MINUTES`) are
    /// removed, and nothing else; the clean-up finds it there. A node that
    /// gives none is refused, writing nothing where the thread works, and
    /// its clean-up removes nothing there.
    #[test]
    fn a_pack_is_written_to_the_threads_own_folder_in_the_nodes_state() {
        use pill_proto::sandbox_jobs::pack_clean_line;
        let dir = tempdir::Dir::new("pack-state");
        let (tree, work, home) = (dir.0.join("tree"), dir.0.join("work"), dir.0.join("home"));
        let state = dir.0.join("node/threads").join(PACKS_FOR);
        for at in [&tree, &work, &home] {
            std::fs::create_dir_all(at).unwrap();
        }
        std::fs::write(work.join("a.txt"), "x").unwrap();
        let kept = state.join(".pill");
        std::fs::create_dir_all(kept.join("attachments")).unwrap();
        let old = ["sandbox-job_OLD.tgz", "sandbox-job_OLD.tgz.list", "sandbox-other.tgz", "attachments/sandbox-job_DEEP.tgz"];
        for name in old.iter().chain(&["sandbox-job_NEW.tgz"]) {
            std::fs::write(kept.join(name), "x").unwrap();
        }
        for name in old {
            assert!(std::process::Command::new("touch").args(["-t", "200001010000"]).arg(kept.join(name)).status().unwrap().success());
        }
        let (code, said, err) = pack_with_state(&tree, Some(&work.to_string_lossy()), &home, Some(&state));
        let (_, _, archive) = said.unwrap_or_else(|| panic!("{code:?} {err}"));
        assert_eq!(PathBuf::from(&archive), kept.join("sandbox-test.tgz"));
        assert_eq!(unpacked(&archive), ["a.txt"]);
        assert!(!tree.join(".pill").exists(), "nothing is written where the thread works");
        let mut left: Vec<String> = std::fs::read_dir(&kept).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["attachments", "sandbox-job_NEW.tgz", "sandbox-other.tgz", "sandbox-test.tgz"], "only its own old archives, there, are removed");
        assert!(kept.join("attachments/sandbox-job_DEEP.tgz").exists());
        // The clean-up, with the node's folder and without.
        let clean = |state: Option<&Path>| {
            let mut sh = std::process::Command::new("sh");
            sh.arg("-c").arg(pack_clean_line("sandbox-test.tgz")).current_dir(&tree).env_remove(pill_proto::sandbox_jobs::THREAD_STATE_VAR).env_remove(pill_proto::sandbox_jobs::SANDBOX_PACKS_VAR);
            if let Some(state) = state {
                sh.env(pill_proto::sandbox_jobs::THREAD_STATE_VAR, state);
            }
            assert!(sh.status().unwrap().success());
        };
        clean(Some(&state));
        assert!(!kept.join("sandbox-test.tgz").exists());
        let (code, said, err) = pack_with_state(&tree, Some(&work.to_string_lossy()), &home, None);
        assert_eq!((code, said), (Some(pill_proto::sandbox_jobs::PACK_REFUSED), None), "{err}");
        assert_eq!(err.trim(), pill_proto::sandbox_jobs::PACK_NO_STATE_SAID);
        assert!(!tree.join(".pill").exists(), "nothing is written where the thread works");
        std::fs::create_dir_all(tree.join(".pill")).unwrap();
        std::fs::write(tree.join(".pill/sandbox-test.tgz"), "theirs").unwrap();
        clean(None);
        assert!(tree.join(".pill/sandbox-test.tgz").exists(), "the clean-up removes nothing where the thread works");
    }

    #[test]
    fn a_folder_under_home_is_packed_from_home() {
        use pill_proto::sandbox_jobs::pack_line;
        assert!(pack_line(Some("~/work/it's"), PACKS_FOR, "a.tgz").contains("cd \"$HOME\"/'work/it'\\''s' || exit 3; "));
        assert!(pack_line(Some("/srv/app/"), PACKS_FOR, "a.tgz").contains("cd '/srv/app' || exit 3; "));
        assert!(!pack_line(None, PACKS_FOR, "a.tgz").contains("cd '"));
    }

    #[test]
    fn a_v1_1_plugin_says_what_its_sandboxes_can_do_and_a_v1_one_still_reads() {
        let v1 = described(&json!({ "api": 1, "name": "Lab", "fields": { "live_sandboxes": true } })).unwrap();
        assert!(v1.capabilities.is_empty());
        let boat = described(&json!({ "api": 1, "name": "boat.dev", "create": ["project", "ttl", "from", "inbound", "isolated"],
            "fields": { "live_sandboxes": true, "stop_action": true, "warm_bases": true }, "capabilities": { "endpoint": true, "resume": true } }))
        .unwrap();
        assert_eq!(boat.capabilities, SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false });
        assert_eq!(boat.create, ["project", "ttl", "from", "inbound", "isolated"]);
        // An endpoint without `--isolated` in `create` is not isolated.
        let open = described(&json!({ "api": 1, "name": "Open", "fields": {}, "capabilities": { "endpoint": true } })).unwrap();
        assert_eq!(open.capabilities, SandboxCapabilities { endpoint: true, ..Default::default() });
        // Capabilities it does not know are passed over; ones said wrongly refused.
        assert!(described(&json!({ "api": 1, "name": "X", "fields": {}, "capabilities": { "teleport": true } })).unwrap().capabilities.is_empty());
        assert!(described(&json!({ "api": 1, "name": "X", "fields": {}, "capabilities": { "endpoint": "yes" } })).is_err());
        assert!(described(&json!({ "api": 1, "name": "X", "fields": {}, "capabilities": [] })).is_err());
    }

    #[test]
    fn a_plugin_may_name_its_most_closed_inbound_mode_and_one_that_does_not_still_runs_threads() {
        // pill-sandbox-lab: `private-only` is its default, and it names no mode.
        let private = described(&json!({ "api": 1, "name": "Lab Sandbox", "create": ["project", "ttl", "from", "inbound", "isolated"],
            "fields": { "live_sandboxes": true, "stop_action": true }, "capabilities": { "endpoint": true, "resume": true } }))
        .unwrap();
        assert_eq!(private.capabilities, SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false });
        let named = described(&json!({ "api": 1, "name": "Lab Sandbox", "create": ["inbound", "isolated"], "fields": {},
            "capabilities": { "endpoint": true, "closed_inbound": "private-only" } }))
        .unwrap();
        assert_eq!(named.capabilities.closed_inbound.as_deref(), Some("private-only"));
        // A mode it cannot be given, or that `create` would not take, is refused.
        for bad in [json!("-x"), json!("private only"), json!(""), json!(true)] {
            let said = json!({ "api": 1, "name": "X", "create": ["inbound"], "fields": {}, "capabilities": { "endpoint": true, "closed_inbound": bad } });
            assert!(described(&said).unwrap_err().contains("closed_inbound"), "{bad}");
        }
        let no_inbound = json!({ "api": 1, "name": "X", "create": ["isolated"], "fields": {}, "capabilities": { "endpoint": true, "closed_inbound": "closed" } });
        assert!(described(&no_inbound).unwrap_err().contains("`inbound` in `create`"));
    }

    #[test]
    fn a_threads_sandbox_is_never_made_open_by_a_plugin_that_cannot_close_it() {
        let all: Vec<String> = CREATE_OPTIONS.iter().map(|o| (*o).to_owned()).collect();
        let asked = ThreadSandbox { thread: "thr_1".into(), project: Some("prj_1".into()), inbound: Some("boat-only".into()), isolated: true, ..Default::default() };
        assert_eq!(thread_create_args(&asked, &all).unwrap().join(" "), "create --image default --thread thr_1 --project prj_1 --inbound boat-only --isolated");
        assert!(thread_create_args(&asked, &["project".into(), "inbound".into()]).unwrap_err().contains("isolated"));
        assert!(thread_create_args(&asked, &["isolated".into()]).unwrap_err().contains("inbound"));
        // The owner's own: no options asked, none passed.
        let owner = ThreadSandbox { thread: "thr_2".into(), ..Default::default() };
        assert_eq!(thread_create_args(&owner, &[]).unwrap().join(" "), "create --image default --thread thr_2");
    }

    #[test]
    fn a_url_key_never_shows_in_an_error() {
        assert_eq!(redact_token("no route to https://x.boat.dev/?_token=abc123&y=1 now"), "no route to https://x.boat.dev/?_token=[redacted]&y=1 now");
        assert_eq!(redact_token("A?_TOKEN=Secret"), "A?_TOKEN=[redacted]");
        assert_eq!(redact_token("q=%5Ftoken%3Dabc def"), "q=%5Ftoken%3D[redacted] def");
        assert_eq!(redact_token("nothing here"), "nothing here");
        assert!(loopback_host("http://127.0.0.1:41932/?_token=x") && loopback_host("http://[::1]:1/"));
        assert!(!loopback_host("http://10.0.0.1/") && !loopback_host("http://localhost:1/"));
    }

    #[test]
    fn a_plugin_may_say_which_options_its_create_takes() {
        let d = described(&json!({ "api": 1, "name": "Lab", "fields": {}, "create": ["ttl", "colour"] })).unwrap();
        assert_eq!(d.create, ["ttl"]);
        assert!(described(&json!({ "api": 1, "name": "Lab", "fields": {} })).unwrap().create.is_empty());
        assert!(described(&json!({ "api": 1, "name": "Lab", "fields": {}, "create": "ttl" })).unwrap_err().contains("`create`"));
    }

    #[cfg(unix)]
    /// A plugin upgraded while the hub runs is followed once it is
    /// described again: what its `create` takes (warm bases) as well as
    /// its fields. One that then fails to describe itself keeps what was
    /// known; an integrated plugin not installed here is refused, quietly.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plugin_described_again_is_followed_and_one_that_fails_keeps_what_was_known() {
        const V1: &str = "#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{\"api\":1,\"name\":\"Lab\",\"create\":[\"ttl\",\"inbound\"],\"fields\":{\"live_sandboxes\":true},\"capabilities\":{\"endpoint\":true}}' ;;\n*) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\nesac\n";
        const V2: &str = "#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{\"api\":1,\"name\":\"Lab\",\"create\":[\"ttl\",\"from\",\"inbound\",\"isolated\"],\"fields\":{\"live_sandboxes\":true,\"warm_bases\":true},\"capabilities\":{\"endpoint\":true,\"resume\":true,\"closed_inbound\":\"private-only\"}}' ;;\n*) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\nesac\n";
        let (dir, plugin) = script("pill-sandbox-upgraded", V1);
        let swap = |text: &str| {
            let next = dir.0.join("next");
            std::fs::write(&next, text).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::rename(&next, &plugin).unwrap();
        };
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let sandboxes = Sandboxes::new(keys);
        let provider = SandboxProvider {
            reach: Default::default(),
            id: pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000007").unwrap(),
            name: "Lab".into(),
            kind: SandboxKind::Custom,
            plugin: plugin.to_string_lossy().into_owned(),
            credential: None,
            fields: SandboxFields { live_sandboxes: true, ..SandboxFields::default() },
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: false,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: SandboxCapabilities { endpoint: true, ..SandboxCapabilities::default() },
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        };

        // v1: no warm bases, and known as such.
        let v1 = sandboxes.describe_provider(&provider).await.unwrap();
        assert!(!v1.fields.warm_bases && !v1.capabilities.isolated);
        assert!(!sandboxes.takes_from(&provider).await);

        // Upgraded: what is known stays v1's until it is described again.
        swap(V2);
        assert!(!sandboxes.takes_from(&provider).await, "known from before");
        let v2 = sandboxes.describe_provider(&provider).await.unwrap();
        assert_eq!(v2.fields, SandboxFields { live_sandboxes: true, warm_bases: true, ..SandboxFields::default() });
        assert_eq!(v2.capabilities, SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: Some("private-only".into()), endpoint_revoke: false });
        assert!(sandboxes.takes_from(&provider).await, "followed with no restart");

        // Broken now: refused, and what was known stays.
        swap("#!/bin/sh\necho nope\nexit 1\n");
        assert!(sandboxes.describe_provider(&provider).await.is_err());
        assert!(sandboxes.takes_from(&provider).await);
        std::fs::remove_file(&plugin).unwrap();
        assert!(sandboxes.describe_provider(&provider).await.unwrap_err().contains("there is no plugin at"));

        // An integrated provider whose plugin is not installed here.
        let missing = SandboxProvider { kind: SandboxKind::Integrated, plugin: "nowhere.example".into(), ..provider.clone() };
        assert!(sandboxes.describe_provider(&missing).await.unwrap_err().contains("is not installed"));
    }

    /// A wake the provider has no room for now is told apart from one
    /// that failed, and no room for a VM from a rate limit: by its code,
    /// or, with none or one pill does not know, by its words; an HTTP 503
    /// alone only with no code at all.
    #[test]
    fn a_resume_out_of_room_is_told_apart_from_one_that_failed() {
        for code in ["capacity_exhausted", "CAPACITY_EXHAUSTED", " no_capacity ", "insufficient_capacity", "no_ready_machine"] {
            assert_eq!(resume_no_room(Some(code), "resume: try later"), Some(NoRoom::Capacity), "{code}");
        }
        for code in ["rate_limited", " busy ", "OVERLOADED"] {
            assert_eq!(resume_no_room(Some(code), "resume: max concurrent VMs reached"), Some(NoRoom::Busy), "the code wins: {code}");
        }
        for why in ["resume: max concurrent VMs reached (60/60)", "resume: Tier-2 active budget exhausted", "resume: the host is at capacity"] {
            assert_eq!(resume_no_room(None, why), Some(NoRoom::Capacity), "{why}");
            assert_eq!(resume_no_room(Some("http_error"), why), Some(NoRoom::Capacity), "an unknown code with words that name VM capacity: {why}");
        }
        for why in ["resume: HTTP 503: max concurrent VMs reached (60/60)", "resume: 503 Service Unavailable", "resume: status 503"] {
            assert_eq!(resume_no_room(None, why), Some(NoRoom::Capacity), "untyped: {why}");
        }
        // A 503 with a code of the plugin's own: a gateway's passing
        // trouble, never a full provider.
        for (code, why) in [(Some("http_503"), "resume: 503 Service Unavailable"), (Some("http_error"), "resume: status 503"), (Some("unavailable"), "resume: HTTP 503")] {
            assert_eq!(resume_no_room(code, why), None, "{code:?} {why}");
        }
        for (code, why) in [
            (None, "resume: cannot wake it now"),
            (Some("unavailable"), "resume: cannot wake it now"),
            (None, "resume: no such sandbox sb-503-x"),
            (None, "resume: exited 1 after 15030 ms"),
            (Some("not_found"), "resume: HTTP 503"),
            (Some("invalid_input"), "resume: max concurrent VMs"),
            (Some("snapshot_expired"), "resume: at capacity"),
        ] {
            assert_eq!(resume_no_room(code, why), None, "{code:?} {why}");
        }
    }

    /// `stop` says a stopped sandbox's state, one its provider no longer
    /// has (`not_found`, however cased or padded) as gone, secrets
    /// redacted, and anything else as a failure to try again.
    #[test]
    fn a_stop_answer_says_stopped_gone_or_failed() {
        let called = |code: i32, out: Value| Called { code: Some(code), out, stdout: String::new(), stderr: String::new(), leaked: false };
        let said = |code: i32, out: Value| stop_outcome(coded(called(code, out), "stop"));
        assert_eq!(said(0, json!({ "id": "sb-1", "state": "stopped" })), Ok(StopOutcome::Stopped("stopped".into())));
        assert_eq!(said(0, json!({ "id": "sb-1", "state": "stopping" })), Ok(StopOutcome::Stopped("stopping".into())));
        assert_eq!(said(0, json!({ "id": "sb-1" })), Ok(StopOutcome::Stopped("stopped".into())), "no state said: stopped");
        for code in ["not_found", " NOT_FOUND ", "Not_Found"] {
            let gone = said(1, json!({ "error": { "code": code, "message": "no sandbox sb-1 at https://x/?api_token=s3cret" } }));
            let Ok(StopOutcome::NotFound(why)) = gone else { panic!("{code:?}: {gone:?}") };
            assert!(why.contains("no sandbox sb-1") && !why.contains("s3cret") && why.contains(REDACTED), "{code:?}: {why}");
        }
        for code in ["unavailable", "http_500", "not_found_yet"] {
            let failed = said(1, json!({ "error": { "code": code, "message": "cannot stop now ?api_token=s3cret" } }));
            let Err(why) = failed else { panic!("{code}: {failed:?}") };
            assert!(why.contains("cannot stop now") && !why.contains("s3cret"), "{code}: {why}");
        }
        let Err(why) = said(1, json!({ "error": { "message": "HTTP 503" } })) else { panic!("no code: a failure") };
        assert!(why.contains("HTTP 503"), "{why}");
    }

    /// An error whose code is empty or blank has none ([`coded`], as
    /// [`plugin_error_code`]): an HTTP 503 said so is out of room, as one
    /// with no code at all, never taken for a code pill does not know.
    #[test]
    fn an_empty_error_code_is_no_code() {
        let called = |out: Value| Called { code: Some(1), out, stdout: String::new(), stderr: String::new(), leaked: false };
        for code in [json!(""), json!("   "), Value::Null] {
            let out = json!({ "error": { "code": code, "message": "HTTP 503 Service Unavailable" } });
            let Err((said, why)) = coded(called(out.clone()), "resume") else { panic!("{out}: an error") };
            assert_eq!(said, None, "{out}");
            assert_eq!(resume_no_room(said.as_deref(), &why), Some(NoRoom::Capacity), "{out}: {why}");
        }
        let Err((said, _)) = coded(called(json!({ "error": { "code": " capacity ", "message": "full" } })), "resume") else { panic!("an error") };
        assert_eq!(said.as_deref(), Some("capacity"), "trimmed as plugin_error_code has it");
        let Err((said, why)) = coded(called(json!({ "error": { "code": "http_503", "message": "HTTP 503 Service Unavailable" } })), "resume") else { panic!("an error") };
        assert_eq!(resume_no_room(said.as_deref(), &why), None, "a code of its own is still typed");
    }

    /// #48008: a provider paused by its operator is told by the code
    /// `provider_paused` (any case) or, with no code or one pill does not
    /// know, by words that say so; never by words that say the account,
    /// its key or its bill, nor a sandbox paused until resumed, nor the
    /// hub's own pushes paused, nor a code that says what else went wrong.
    #[test]
    fn a_provider_paused_by_its_operator_is_told_apart_from_a_pause_for_good() {
        for (code, why) in [
            (Some("provider_paused"), "resume: paused"),
            (Some(" PROVIDER_PAUSED "), "create: cannot make one now"),
            (None, "resume: home-sandboxd is paused by operator"),
            (None, "provider_paused: create: paused by its owner"),
            (None, "create: Home Sandbox is paused by its operator"),
            (None, "resume: the provider is paused"),
            (None, "Home Sandbox is paused and cannot wake this thread's sandbox now (x). It stays asleep and wakes with a later turn."),
            (Some("unavailable"), "resume: home-sandboxd is paused by operator"),
            (Some("http_error"), "create: provider is paused"),
        ] {
            assert!(is_provider_paused(code, why), "{code:?} {why}");
        }
        for (code, why) in [
            (Some("provider_paused"), "forbidden: account paused for billing"),
            (Some("provider_paused"), "unauthorized: paused"),
            (None, "forbidden: account paused for billing"),
            (None, "resume: payment required: provider is paused"),
            (None, "resume: insufficient credits, paused by operator"),
            (None, "resume: invalid api key"),
            (None, "create: invalid_api_key: paused by its owner"),
            (None, "resume: unauthenticated: provider is paused"),
            (None, "resume: the account is disabled: provider is paused"),
            (Some("sandbox_paused"), "E2B's sandbox sbx_1 is paused: resume it first"),
            (None, "sandbox_paused: paused by its owner"),
            (None, "pushes of pill-node into this provider's sandboxes are paused"),
            (None, "resume: cannot wake it now"),
            (None, "resume: paused"),
            (Some("capacity_exhausted"), "resume: provider is paused"),
            (Some("not_found"), "resume: provider is paused"),
            (Some("snapshot_expired"), "resume: provider is paused"),
            (Some("forbidden"), "resume: provider is paused"),
        ] {
            assert!(!is_provider_paused(code, why), "{code:?} {why}");
        }
        assert!(is_provider_paused_text("Resume: HOME-SANDBOXD IS PAUSED BY OPERATOR"));
        assert!(!is_provider_paused_text("forbidden: account paused for billing"));
        assert!(!is_provider_paused_text("this sandbox is paused while its disk grows; it resumes by itself"));
    }

    /// A wake refused because its provider is paused by its operator is
    /// told as such ([`ResumeOutcome::ProviderPaused`], secrets redacted),
    /// never as a failure nor a sandbox gone.
    #[test]
    fn a_resume_refused_by_a_paused_provider_says_so() {
        let called = |out: Value| Called { code: Some(1), out, stdout: String::new(), stderr: String::new(), leaked: false };
        let said = |out: Value| resume_outcome(coded(called(out), "resume"));
        let paused = said(json!({ "error": { "code": "provider_paused", "message": "home-sandboxd is paused by operator ?api_token=s3cret" } }));
        let Ok(ResumeOutcome::ProviderPaused(why)) = paused else { panic!("{paused:?}") };
        assert!(why.contains("paused by operator") && !why.contains("s3cret"), "{why}");
        let uncoded = said(json!({ "error": { "message": "home-sandboxd is paused by operator" } }));
        assert!(matches!(uncoded, Ok(ResumeOutcome::ProviderPaused(_))), "{uncoded:?}");
        let billing = said(json!({ "error": { "code": "forbidden", "message": "account paused for billing" } }));
        assert!(billing.is_err(), "{billing:?}");
        assert_eq!(said(json!({ "error": { "code": "snapshot_expired", "message": "gone" } })), Ok(ResumeOutcome::SnapshotExpired));
        assert_eq!(said(json!({ "error": { "code": "not_found", "message": "provider is paused" } })), Ok(ResumeOutcome::NotFound));
        assert!(matches!(said(json!({ "error": { "code": "capacity_exhausted", "message": "full" } })), Ok(ResumeOutcome::CapacityExhausted(_))));
        let ok = resume_outcome(coded(Called { code: Some(0), out: json!({ "id": "sb-1", "state": "running" }), stdout: String::new(), stderr: String::new(), leaked: false }, "resume"));
        assert_eq!(ok, Ok(ResumeOutcome::Running));
    }

    /// A wake whose sandbox was still stopping as the call's time ran out
    /// says so by its code, put before words that lack it (E2B's, Blaxel's,
    /// Morph's) and never twice (boat.dev's have it), secrets redacted: so
    /// a transfer waits it out. Any other failure is said in its own words.
    #[test]
    fn a_resume_of_a_sandbox_still_stopping_keeps_its_code() {
        let called = |out: Value| Called { code: Some(1), out, stdout: String::new(), stderr: String::new(), leaked: false };
        let said = |code: &str, message: &str| match resume_outcome(coded(called(json!({ "error": { "code": code, "message": message } })), "resume")) {
            Err(why) => why,
            other => panic!("{code}: {message}: {other:?}"),
        };
        for message in [
            "E2B was still pausing sbx_1 when the call's time was up: E2B answered 409 (409): pausing",
            "blaxel.ai's sandbox sbx-1 was still being archived when `resume` ran out of time",
            "Morph Cloud was still pausing morphvm_1 when the call's time was up",
        ] {
            for code in ["sandbox_stopping", " Sandbox_Stopping "] {
                let why = said(code, message);
                assert_eq!(why, format!("sandbox_stopping: resume: {message}"));
                assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out: {why}");
            }
        }
        for message in ["boat.dev answered 409 (sandbox_stopping): stop in flight", "boat.dev answered 409 (SANDBOX_STOPPING)"] {
            let why = said("sandbox_stopping", message);
            assert_eq!(why, format!("resume: {message}"), "its code never said twice");
            assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out: {why}");
        }
        let why = said("sandbox_stopping", "stopping at https://x/?api_token=s3cret");
        assert!(why.starts_with("sandbox_stopping: resume: stopping at ") && why.contains(REDACTED) && !why.contains("s3cret"), "{why}");
        for code in ["resume_failed", "unauthorized", "sandbox_paused", "timeout", "sandbox_stopping_late"] {
            assert_eq!(said(code, "Morph Cloud could not wake it"), "resume: Morph Cloud could not wake it", "{code}");
        }
        assert_eq!(resume_outcome(Err((None, "resume: cannot wake it now".into()))), Err("resume: cannot wake it now".into()), "no code: none said");
    }

    /// A provider seen paused is taken as paused for
    /// [`PROVIDER_PAUSE_TTL`] and no longer, its words redacted; cleared,
    /// at once; and only that provider.
    #[test]
    fn a_provider_seen_paused_is_kept_paused_for_a_while_and_no_longer() {
        let dir = std::env::temp_dir().join(format!("pill-provider-paused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let sandboxes = Sandboxes::new(keys);
        let home = SandboxProviderId::parse("sbx_01JD0000000000000000000004").unwrap();
        let boat = SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap();
        let at = Instant::now();
        assert_eq!(sandboxes.provider_paused_reason_at(&home, at), None);
        sandboxes.note_provider_paused_at(&home, "resume: paused by operator ?api_token=s3cret", at);
        let why = sandboxes.provider_paused_reason_at(&home, at + Duration::from_secs(1)).unwrap();
        assert!(why.contains("paused by operator") && !why.contains("s3cret") && why.contains(REDACTED), "{why}");
        assert_eq!(sandboxes.provider_paused_reason_at(&boat, at), None, "only the one seen paused");
        assert!(sandboxes.provider_paused_reason_at(&home, at + PROVIDER_PAUSE_TTL - Duration::from_millis(1)).is_some());
        assert_eq!(sandboxes.provider_pause_seen_at(&home, at + Duration::from_secs(1)).map(|(_, seen)| seen.until), Some(at + PROVIDER_PAUSE_TTL), "let go when its time is up");
        assert_eq!(sandboxes.provider_paused_reason_at(&home, at + PROVIDER_PAUSE_TTL), None, "let go once its time is up");
        assert!(sandboxes.paused.lock().unwrap().is_empty(), "and pruned");
        // Seen again, then cleared: at once, and only that one.
        sandboxes.note_provider_paused(&home, "provider_paused: resume: paused");
        sandboxes.note_provider_paused(&boat, "provider_paused: create: paused");
        assert!(sandboxes.provider_paused_reason(&home).is_some());
        sandboxes.forget_lists_by_id(home.as_str());
        assert!(sandboxes.provider_paused_reason(&home).is_some(), "forgetting its lists is not an answer");
        sandboxes.clear_provider_paused(home.as_str());
        assert_eq!(sandboxes.provider_paused_reason(&home), None);
        assert!(sandboxes.provider_paused_reason(&boat).is_some());
        // Who holds a sighting is told once it is over, whether or not it
        // was let go meanwhile; one seen after that is a pause of its own.
        let mut told = sandboxes.unpauses();
        let seen = sandboxes.note_provider_paused(&home, "provider_paused: create: paused");
        assert_eq!(sandboxes.provider_pause_seen(&home).map(|(_, s)| s), Some(seen), "the sighting noted is the one kept");
        assert!(sandboxes.provider_unpaused(&home) == seen.unpaused && !told.has_changed().unwrap());
        sandboxes.clear_provider_paused(home.as_str());
        assert!(sandboxes.provider_unpaused(&home) > seen.unpaused && told.has_changed().unwrap());
        told.borrow_and_update();
        assert_eq!(sandboxes.note_provider_paused(&home, "provider_paused: create: paused").unpaused, sandboxes.provider_unpaused(&home));
        assert_eq!(sandboxes.provider_unpaused(&boat), 0, "only that one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------- upload, exec, look and pull resilience

    /// A piece sent is under 1.1 MB and a multiple of 3 (and of 1024), so
    /// no piece's base64 but the last is padded; each piece has its own
    /// file, in order.
    #[test]
    fn an_upload_piece_is_small_and_its_base64_never_padded() {
        assert_eq!((UPLOAD_PIECE % 3, UPLOAD_PIECE % 1024), (0, 0));
        const { assert!(UPLOAD_PIECE < 1_100_000) };
        let text = crate::pictures::base64_encode(&vec![7u8; UPLOAD_PIECE]);
        assert!(!text.contains('=') && text.len() == UPLOAD_PIECE / 3 * 4);
        assert_eq!(upload_part_path("/s/pill-job-j.b64", 7), "/s/pill-job-j.b64.p000007");
        assert_eq!(upload_parts_glob("/s/a b.b64"), "'/s/a b.b64'.p[0-9][0-9][0-9][0-9][0-9][0-9]");
    }

    /// A folder and its prune script sent in pieces (one half-written piece
    /// a lost answer left beside them) unpack whole, in order, and leave
    /// nothing of what was sent; a folder in pieces that cannot be unpacked
    /// fails as one, and so does a folder found in neither form, the
    /// prune's pieces dropped with it.
    #[test]
    fn a_folder_and_its_prune_script_sent_in_pieces_unpack_whole_and_leave_nothing() {
        let dir = tempdir::Dir::new("unpack-parts");
        let src = dir.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        std::fs::write(src.join("b.txt"), "b").unwrap();
        let tgz = dir.0.join("a.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(&src).arg("a.txt").arg("b.txt").status().unwrap().success());
        let tgz = std::fs::read(&tgz).unwrap();
        // `text` (base64) in `n` pieces, cut where the hub cuts its bytes.
        let pieces = |text: &str, n: usize| -> Vec<String> {
            let per = (text.len() / 4).div_ceil(n).max(1) * 4;
            text.as_bytes().chunks(per).map(|c| String::from_utf8(c.to_vec()).unwrap()).collect()
        };
        let run = |name: &str, folder: Option<&[u8]>, prune: &str| {
            let at = dir.0.join(name);
            let (job, work) = (at.join("job"), at.join("work"));
            std::fs::create_dir_all(&job).unwrap();
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("stale.txt"), "old").unwrap();
            let sent = at.join("sent.b64").to_string_lossy().into_owned();
            if let Some(bytes) = folder {
                let all = pieces(&crate::pictures::base64_encode(bytes), 3);
                assert_eq!(all.len(), 3);
                for (n, piece) in all.iter().enumerate() {
                    std::fs::write(upload_part_path(&sent, n), piece).unwrap();
                }
            }
            std::fs::write(format!("{}.tmp", upload_part_path(&sent, 3)), "half").unwrap();
            let p = at.join("sent.prune").to_string_lossy().into_owned();
            for (n, piece) in pieces(&crate::pictures::base64_encode(prune.as_bytes()), 2).iter().enumerate() {
                std::fs::write(upload_part_path(&p, n), piece).unwrap();
            }
            let line = format!("{}echo ran", unpack_first(&job.to_string_lossy(), &sent, Some(&p)));
            let out = std::process::Command::new("sh").arg("-c").arg(line).current_dir(&work).output().unwrap();
            let mut left: Vec<String> = std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("sent")).collect();
            left.sort();
            (out, job, work, left)
        };
        let script = prune_script(&set_of(&["stale.txt"]), &set_of(&["a.txt", "b.txt"]));
        let (out, job, work, left) = run("whole", Some(&tgz), &script);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ran\n");
        assert!(!work.join("stale.txt").exists(), "pruned first");
        assert_eq!((std::fs::read_to_string(work.join("a.txt")).unwrap(), std::fs::read_to_string(work.join("b.txt")).unwrap()), ("a".into(), "b".into()));
        assert!(left.is_empty(), "{left:?}");
        assert!(!job.join("prune").exists() && !job.join(UNPACK_MARK).exists());

        let (out, job, _, left) = run("broken", Some(b"not a tar at all, nor gzip"), &script);
        assert_eq!(out.status.code(), Some(UNPACK_FAILED), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "the command never ran");
        assert!(String::from_utf8_lossy(&out.stderr).ends_with("sandbox: the folder could not be unpacked\n"), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(job.join(UNPACK_MARK).exists());
        assert!(left.is_empty(), "{left:?}");

        let (out, job, work, left) = run("missing", None, &script);
        assert_eq!(out.status.code(), Some(UNPACK_FAILED), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "never run on a folder missing");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "sandbox: the folder could not be unpacked\n");
        assert!(job.join(UNPACK_MARK).exists());
        assert!(work.join("stale.txt").exists(), "nothing pruned");
        assert!(left.is_empty(), "the prune's pieces are dropped too: {left:?}");
    }

    #[cfg(unix)]
    /// A piece whose answer was lost (it was written) is sent again, and
    /// replaces itself: the folder arrives byte for byte. A piece refused
    /// for good is sent once, and the job fails over.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_piece_whose_answer_was_lost_is_sent_again_and_never_doubled() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let src = dir.0.join("src");
        std::fs::create_dir_all(&src).unwrap();
        // A file that does not compress, so the folder is two pieces.
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let big: Vec<u8> = (0..UPLOAD_PIECE + UPLOAD_PIECE / 2)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        std::fs::write(src.join("big.bin"), &big).unwrap();
        let archive = dir.0.join("big.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&src).arg("big.bin").status().unwrap().success());
        let size = std::fs::metadata(&archive).unwrap().len();
        assert!(size > UPLOAD_PIECE as u64 && size < 2 * UPLOAD_PIECE as u64, "{size}");
        std::fs::write(dir.0.join("upload-lost"), "2").unwrap();
        let command = format!("cmp big.bin {} && echo same", sh_quote(&src.join("big.bin").to_string_lossy()));
        let mut run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
        run.folder = Some(archive.clone());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "same\n");
        let (first, second) = (upload_part_path(&run.sent(), 0), upload_part_path(&run.sent(), 1));
        assert_eq!(lines(&dir.0.join("uploads")), [first.clone(), first.clone(), first, second], "the lost piece sent again, twice, and no other");
        let left: Vec<String> = std::fs::read_dir(dir.0.join("state")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".b64")).collect();
        assert!(left.is_empty(), "{left:?}");

        // Refused for good: sent once.
        std::fs::remove_file(dir.0.join("uploads")).unwrap();
        std::fs::write(dir.0.join("upload-refused"), "").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.starts_with("sending the folder exited 1: refused for good"), "{why}");
        assert!(!why.contains("tried"), "{why}");
        assert_eq!(lines(&dir.0.join("uploads")).len(), 1, "never sent again");
        assert!(end.fail_over, "nothing ran: {end:?}");
    }

    #[cfg(unix)]
    /// A sandbox made for a job it was to keep, broken before the job's
    /// start was asked, is destroyed and let go of (what was noted of it
    /// too), its end says so (`sandbox_destroyed`), and the job may fail
    /// over: its runner is never told it as the one the job keeps. Once its
    /// command started, it is kept whatever the command came to, and told
    /// once; and a sandbox the job was given, not made for it, is never
    /// destroyed, told, nor failed over from.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_broken_before_its_start_is_destroyed_and_let_go() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let kept = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let (on_kept, told) = kept_told();
        let mut run = job_run(&plugin, "echo never", kept.clone());
        run.on_kept = Some(on_kept.clone());
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!((end.state, end.fail_over, end.sandbox_destroyed), (JobState::Failed, true, true), "{end:?} {}", seen.all());
        assert!(told.lock().unwrap().is_empty(), "never told as the one it keeps");
        let made = lines(&dir.0.join("made"));
        assert_eq!(lines(&dir.0.join("destroyed")), made);
        assert!(seen.text(Stderr).contains(&format!("sandbox: destroyed {}\n", made[0])) && !seen.text(Stderr).contains("sandbox: kept "), "{}", seen.all());
        assert!(ledger.all().is_empty(), "{:?}", ledger.all());
        assert_eq!(ledger.upload_manifest(&run.provider_id, &made[0]), None, "nothing noted of it is left");
        assert!(lines(&dir.0.join("ended")).is_empty(), "nothing started, nothing ended");

        // Started: kept, failing or not.
        std::fs::remove_file(dir.0.join("stopped")).unwrap();
        let mut run = job_run(&plugin, "exit 3", kept.clone());
        run.on_kept = Some(on_kept.clone());
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end, JobEnd { state: JobState::Failed, exit_code: Some(3), reason: None, fail_over: false, timed_out: false, sandbox_destroyed: false, retry_fresh: false, not_given: false }, "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(lines(&dir.0.join("destroyed")).len(), 1, "kept");
        assert_eq!(*told.lock().unwrap(), [made[1].clone()], "told once, the one it keeps");

        // Given it, and found broken: never destroyed.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let mut run = job_run(&plugin, "echo never", kept);
        run.on_kept = Some(on_kept);
        let (_, end) = run_in_reached(&run, made[1].clone(), false, until, &|_, _| {}, no_stop(), Some(&ledger)).await;
        assert_eq!((end.state, end.fail_over, end.sandbox_destroyed), (JobState::Failed, false, false), "{end:?}");
        assert_eq!(lines(&dir.0.join("destroyed")).len(), 1, "a sandbox given is the member's");
        assert_eq!(told.lock().unwrap().len(), 1, "nor told");
    }

    /// Where a run says the sandbox it keeps ([`JobRun::on_kept`]), and each
    /// it said.
    fn kept_told() -> (KeptSink, Arc<Mutex<Vec<String>>>) {
        let told: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = told.clone();
        let sink: KeptSink = Arc::new(move |id| {
            into.lock().unwrap().push(id);
            Box::pin(async {})
        });
        (sink, told)
    }

    #[cfg(unix)]
    /// The sandbox a job keeps is told right before its command's start is
    /// asked, past everything that may still fail it over (its folder is all
    /// sent): a job stopped as it is told ends with its sandbox kept, never
    /// destroyed nor failed over. One stopped before is destroyed, and never
    /// told.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_is_told_past_the_last_failover_and_right_before_its_start() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let kept = pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() };
        let asked = Arc::new(AtomicBool::new(false));
        let (stop, stopped) = tokio::sync::watch::channel(false);
        let told: Arc<Mutex<Vec<(String, bool, usize)>>> = Arc::default();
        let mut run = job_run(&plugin, "sleep 60", kept.clone());
        run.folder = Some(small_archive(&dir.0));
        run.start_asked = Some(asked.clone());
        run.on_kept = Some({
            let (told, asked, uploads) = (told.clone(), asked.clone(), dir.0.join("uploads"));
            Arc::new(move |id| {
                told.lock().unwrap().push((id, asked.load(Ordering::Acquire), lines(&uploads).len()));
                let _ = stop.send(true);
                Box::pin(async {})
            })
        });
        let (end, seen) = run_seen(&run, stopped, Some(&ledger)).await;
        let made = lines(&dir.0.join("made"));
        assert_eq!(*told.lock().unwrap(), [(made[0].clone(), false, 1)], "told once, its folder sent and its start not asked");
        assert!(asked.load(Ordering::Acquire), "its start is asked whatever comes after");
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Stopped, false, false, false), "{end:?} {}", seen.all());
        assert!(lines(&dir.0.join("destroyed")).is_empty(), "told: never destroyed for it");
        assert_eq!(ledger.all().iter().map(|l| (l.sandbox.clone(), l.kept, l.doomed)).collect::<Vec<_>>(), [(made[0].clone(), true, false)]);

        // Stopped before: destroyed, never told.
        let (on_kept, told) = kept_told();
        let mut run = job_run(&plugin, "echo never", kept);
        run.on_kept = Some(on_kept);
        let (_stop, stopped) = tokio::sync::watch::channel(true);
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-early")).unwrap();
        let end = run_in(&run, "sb-early".into(), true, until, &|_, _| {}, stopped, Some(&ledger)).await;
        assert_eq!((end.state, end.fail_over, end.sandbox_destroyed), (JobState::Stopped, false, true), "{end:?}");
        assert_eq!(lines(&dir.0.join("destroyed")), ["sb-early"]);
        assert!(told.lock().unwrap().is_empty(), "never told");
    }

    /// A small folder's archive, sent in one piece.
    fn small_archive(dir: &Path) -> PathBuf {
        let src = dir.join("small-src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("hello.txt"), "hello\n").unwrap();
        let archive = dir.join("small.tgz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&src).arg("hello.txt").status().unwrap().success());
        archive
    }

    /// A folder's archive of about `bytes` that does not compress, so it
    /// is sent in as many pieces as `bytes` fills ([`UPLOAD_PIECE`]).
    fn noisy_archive(dir: &Path, name: &str, bytes: usize) -> PathBuf {
        let src = dir.join(format!("{name}-src"));
        std::fs::create_dir_all(&src).unwrap();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let noise: Vec<u8> = (0..bytes)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        std::fs::write(src.join("big.bin"), &noise).unwrap();
        let archive = dir.join(format!("{name}.tgz"));
        assert!(std::process::Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(&src).arg("big.bin").status().unwrap().success());
        archive
    }

    /// An upload's deadline grows with its folder, within bounds.
    #[test]
    fn an_uploads_time_grows_with_its_folder_within_bounds() {
        const MIB: u64 = 1024 * 1024;
        assert_eq!(upload_budget(0), Duration::from_secs(180));
        assert_eq!(upload_budget(1), Duration::from_secs(184), "each MiB begun counts");
        assert_eq!(upload_budget(55 * MIB), Duration::from_secs(400));
        assert_eq!(upload_budget(384 * MIB), Duration::from_secs(900), "at most 15 minutes");
        assert_eq!(upload_budget(u64::MAX), Duration::from_secs(900));
        assert!(UPLOAD_PART_WITHIN < UPLOAD_WITHIN && UPLOAD_PART_WITHIN <= UPLOAD_BASE_WITHIN);
    }

    /// A made sandbox that stalls sending the folder (each send hangs) is
    /// given up once the upload's own time runs out, long before the
    /// job's: destroyed, and a fresh one may take the job, never said
    /// timed out. With less of the job's time left than another send may
    /// take, a lost piece gives it up at once, as a `status` blip does.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_that_stalls_past_its_time_gives_its_sandbox_up_for_a_fresh_one() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        std::fs::write(dir.0.join("upload-slow"), "20").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        run.folder = Some(archive.clone());
        UPLOAD_WITHIN_FOR.lock().unwrap().push((run.job.clone(), Duration::from_secs(1)));
        let started = Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert!(started.elapsed() < Duration::from_secs(10), "never waits out the stalled send: {:?}", started.elapsed());
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out), (JobState::Failed, true, true, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.starts_with("sending the folder did not finish within 1 s (") && why.ends_with(" MiB)"), "{why}");
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1);
        assert_eq!(lines(&dir.0.join("destroyed")), made, "the stalled one is destroyed");
        assert!(lines(&dir.0.join("ended")).is_empty(), "nothing started, nothing ended");
        assert_eq!(lines(&dir.0.join("upload-timeouts")), ["1"], "a send is told only what is left of the upload's time");
        std::fs::remove_file(dir.0.join("upload-slow")).unwrap();

        // Too little of the job's time left for another send: at once.
        std::fs::write(dir.0.join("upload-lost"), "1").unwrap();
        let timeout_s = u32::try_from(UPLOAD_PART_WITHIN.as_secs()).unwrap() - 10;
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox { timeout_s: Some(timeout_s), ..pill_proto::JobSandbox::default() });
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out), (JobState::Failed, true, true, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("answered 504") && why.ends_with("(too little time left to send it again)"), "{why}");
        assert_eq!(lines(&dir.0.join("uploads")).len(), 2, "the stalled send, then one lost, never sent again");
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));
        let told = lines(&dir.0.join("upload-timeouts"));
        let lost: u64 = told.last().unwrap().parse().unwrap();
        assert!(told.len() == 2 && (1..=u64::from(timeout_s)).contains(&lost) && lost < UPLOAD_PART_WITHIN.as_secs(), "told only what is left of the job's time: {told:?}");
    }

    /// A sandbox the job was given (named) that stalls sending its folder
    /// fails once the upload's own time runs out, long before the job's,
    /// said so, but never fails over nor is destroyed: no fresh sandbox
    /// may take its job. One that stalls sending its prune script, its
    /// folder all sent, says no folder's progress beside it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_named_sandbox_that_stalls_its_upload_fails_early_and_never_fails_over() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
        let ledger = Ledger::new(dir.0.join("data/sandbox-jobs.json"));
        std::fs::write(dir.0.join("upload-slow"), "20").unwrap();
        let run = kept_job(&plugin, "echo never", Some(tgz(&dir.0.join("a.tgz"), &["one", "two"])));
        UPLOAD_WITHIN_FOR.lock().unwrap().push((run.job.clone(), Duration::from_secs(1)));
        let started = Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert!(started.elapsed() < Duration::from_secs(10), "never waits out the stalled send: {:?}", started.elapsed());
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out, end.sandbox_destroyed), (JobState::Failed, false, false, false, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.starts_with("sending the folder did not finish within 1 s (") && why.ends_with(" MiB)"), "{why}");
        assert!(lines(&dir.0.join("destroyed")).is_empty() && lines(&dir.0.join("made")).is_empty(), "the named one is never destroyed");
        std::fs::remove_file(dir.0.join("upload-slow")).unwrap();

        // Sent whole, then one holding less: its prune script stalls.
        let run = kept_job(&plugin, "true", Some(tgz(&dir.0.join("a.tgz"), &["one", "two"])));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!(end.state, JobState::Done, "{}", seen.all());
        std::fs::write(dir.0.join("upload-slow"), "20").unwrap();
        std::fs::write(dir.0.join("upload-slow-on"), ".prune.").unwrap();
        let run = kept_job(&plugin, "echo never", Some(tgz(&dir.0.join("b.tgz"), &["one"])));
        UPLOAD_WITHIN_FOR.lock().unwrap().push((run.job.clone(), Duration::from_secs(3)));
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out), (JobState::Failed, false, false, false), "{end:?} {}", seen.all());
        assert_eq!(end.reason.as_deref(), Some("sending what to remove did not finish within 3 s"), "{}", seen.all());
        let err = seen.text(Stderr);
        assert!(err.contains("sandbox: sent the folder (") && err.contains(" MiB)\n") && !err.contains(" MB)"), "{err}");
        assert!(lines(&dir.0.join("destroyed")).is_empty());
    }

    /// A piece sent again says so on one line: only the first of its
    /// error's lines, every secret in it redacted, though the hub's own
    /// words of a call (never redacted before) may hold one.
    #[test]
    fn a_piece_sent_again_says_so_on_one_line_its_secrets_hidden() {
        let why = format!("sending the folder exited 1: boom key={SECRET}\n  at line 2\nat line 3");
        let line = retry_line(&why, 0, 2, &[SECRET]);
        assert_eq!(line, format!("sandbox: sending the folder exited 1: boom key={REDACTED} (piece 1); trying again (2 of {UPLOAD_PART_TRIES})\n"));
        assert_eq!(line.matches('\n').count(), 1, "{line}");
        assert_eq!(retry_line("\n\n  sending the folder: lost\nmore", 4, 3, &[]), format!("sandbox: sending the folder: lost (piece 5); trying again (3 of {UPLOAD_PART_TRIES})\n"));
        // A secret of many lines that begins on the first line is hidden
        // whole: its first line never shows alone.
        const PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIIfirst\nMIIsecond\n-----END PRIVATE KEY-----";
        let line = retry_line(&format!("sending the folder: key={PEM} refused\nmore"), 0, 2, &[PEM]);
        assert_eq!(line, format!("sandbox: sending the folder: key={REDACTED} refused (piece 1); trying again (2 of {UPLOAD_PART_TRIES})\n"));
        assert_eq!(retry_line("", 0, 2, &[]), format!("sandbox: it failed (piece 1); trying again (2 of {UPLOAD_PART_TRIES})\n"));
    }

    /// A sandbox that loses a send of piece after piece is given up once
    /// [`UPLOAD_TOTAL_RETRIES`] were sent again in all, though no one piece
    /// ran out of its own tries: a fresh one may take the job.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_flaky_piece_after_piece_is_given_up_after_its_retries_in_all() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = noisy_archive(&dir.0, "flaky", 7 * UPLOAD_PIECE + UPLOAD_PIECE / 2);
        let pieces = std::fs::metadata(&archive).unwrap().len().div_ceil(UPLOAD_PIECE as u64);
        assert!(pieces > u64::from(UPLOAD_TOTAL_RETRIES), "{pieces}");
        std::fs::write(dir.0.join("upload-flaky"), "").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out), (JobState::Failed, true, true, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("answered 504") && why.ends_with(&format!("(too many transient upload retries: {UPLOAD_TOTAL_RETRIES})")), "{why}");
        let retries = UPLOAD_TOTAL_RETRIES as usize;
        assert_eq!(lines(&dir.0.join("uploads")).len(), 2 * retries + 1, "each piece sent again once, until the last one lost");
        assert_eq!(seen.text(Stderr).matches("; trying again (2 of 3)\n").count(), retries, "{}", seen.all());
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")), "the flaky one is destroyed");
    }

    /// A folder sent in many pieces says how far it got as it goes, and
    /// each piece sent again says so, its error's secrets hidden; one sent
    /// in one piece says only that it was sent. A piece lost fewer times
    /// than its tries arrives all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_large_upload_says_how_far_it_got_and_each_piece_sent_again() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = noisy_archive(&dir.0, "large", 5 * UPLOAD_PIECE + UPLOAD_PIECE / 2);
        std::fs::write(dir.0.join("upload-lost"), (UPLOAD_PART_TRIES - 1).to_string()).unwrap();
        // One secret the plugin is given (redacted by its call), and one
        // only hidden (a job's kept secret: redacted by the hub alone).
        const ONLY_HIDDEN: &str = "ghp_only0hidden0not0in0env";
        let lost = json!({ "error": { "code": "sandbox_unresponsive", "message": format!("boat.dev answered 504 (gateway_timeout): key={SECRET} token={ONLY_HIDDEN}") } });
        std::fs::write(dir.0.join("upload-lost-says"), lost.to_string()).unwrap();
        let mut run = job_run(&plugin, "test -s big.bin && echo here", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        run.hidden.push(ONLY_HIDDEN.into());
        assert!(run.env.iter().all(|(_, v)| !v.contains(ONLY_HIDDEN)));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "here\n");
        let err = seen.text(Stderr);
        let (going, sent) = (err.find("sandbox: sending folder (").unwrap_or(usize::MAX), err.find("sandbox: sent the folder (").unwrap_or(0));
        assert!(going < sent, "{err}");
        assert!(err.contains(" MiB / ") && err.contains(" MiB)\n"), "{err}");
        for again in ["(piece 1); trying again (2 of 3)\n", "(piece 1); trying again (3 of 3)\n"] {
            assert!(err.contains(again), "{again}: {err}");
        }
        assert!(err.contains("answered 504") && !seen.all().contains(SECRET) && !seen.all().contains(ONLY_HIDDEN), "{err}");
        assert!(err.contains(&format!("token={REDACTED}")), "{err}");

        // One piece: no progress, nothing sent again.
        let mut run = job_run(&plugin, "echo small", pill_proto::JobSandbox::default());
        run.folder = Some(small_archive(&dir.0));
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        let err = seen.text(Stderr);
        assert!(err.contains("sandbox: sent the folder (") && !err.contains("sending folder") && !err.contains("trying again"), "{err}");
    }

    #[cfg(unix)]
    /// A sandbox made for a job that never answered before its command's
    /// start was asked (each send of a piece of its folder a gateway's 504,
    /// or its `status`) is destroyed, and the job fails over saying a fresh
    /// sandbox may take it ([`JobEnd::retry_fresh`]). One refused for good,
    /// or said stopped, fails over all the same, never saying so.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_made_sandbox_unanswered_before_its_start_says_a_fresh_one_may_run_it() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        let run_once = |asked: pill_proto::JobSandbox| {
            let mut run = job_run(&plugin, "echo never", asked);
            run.folder = Some(archive.clone());
            run
        };
        // Each send of its one piece unanswered.
        std::fs::write(dir.0.join("upload-lost"), UPLOAD_PART_TRIES.to_string()).unwrap();
        let (end, seen) = run_seen(&run_once(pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Failed, true, true, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("answered 504") && why.ends_with(&format!("(tried {UPLOAD_PART_TRIES} times)")), "{why}");
        assert_eq!(lines(&dir.0.join("uploads")).len(), UPLOAD_PART_TRIES as usize, "sent as often as it is tried, no more");
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1);
        assert_eq!(lines(&dir.0.join("destroyed")), made, "the broken one is destroyed");
        assert!(lines(&dir.0.join("ended")).is_empty(), "nothing started, nothing ended");

        // Refused for good: it fails over, never said worth a fresh one.
        std::fs::remove_file(dir.0.join("upload-lost")).unwrap();
        std::fs::write(dir.0.join("upload-refused"), "").unwrap();
        let (end, seen) = run_seen(&run_once(pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh), (JobState::Failed, true, false), "{end:?} {}", seen.all());
        assert!(end.reason.clone().unwrap_or_default().contains("refused for good"), "{end:?}");
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 2);
        assert_eq!(lines(&dir.0.join("destroyed")), made);
        std::fs::remove_file(dir.0.join("upload-refused")).unwrap();

        // Its `status` unanswered before anything was sent, each time it
        // is asked: the same as a piece unanswered, once asked as often as
        // it is tried, no more.
        std::fs::write(dir.0.join("status-unanswered"), "").unwrap();
        let (end, seen) = run_seen(&run_once(pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh), (JobState::Failed, true, true), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("answered 504") && why.ends_with(&format!("(tried {STATUS_TRIES} times)")), "{why}");
        assert_eq!(lines(&dir.0.join("status-failed")).len(), STATUS_TRIES as usize, "asked as often as it is tried, no more");
        std::fs::remove_file(dir.0.join("status-unanswered")).unwrap();

        // Said stopped: its provider answered, so never a fresh one.
        std::fs::write(dir.0.join("stopped"), "").unwrap();
        let (end, seen) = run_seen(&run_once(pill_proto::JobSandbox::default()), no_stop(), None).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh), (JobState::Failed, true, false), "{end:?} {}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 4);
        assert_eq!(lines(&dir.0.join("destroyed")), made, "each made for it destroyed");
        assert_eq!(lines(&dir.0.join("uploads")).len(), UPLOAD_PART_TRIES as usize + 1, "nothing sent to one never running");
    }

    #[cfg(unix)]
    /// A made sandbox whose `status` goes unanswered a time or two before
    /// its command's start (a gateway's 504) is asked again a moment
    /// later, in place: the job runs there, never destroying it for a
    /// fresh one. Unanswered once fewer than [`STATUS_TRIES`] in a row,
    /// any answer between, it never gives up on it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_made_sandbox_whose_status_blips_before_its_start_is_asked_again_in_place() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        let blips = STATUS_TRIES - 1;
        std::fs::write(dir.0.join("status-unanswered"), blips.to_string()).unwrap();
        let mut run = job_run(&plugin, "cat hello.txt", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.fail_over, end.retry_fresh), (JobState::Done, Some(0), false, false), "{end:?} {}", seen.all());
        assert_eq!(seen.text(pill_proto::wire::JobStream::Stdout), "hello\n", "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1, "no fresh sandbox made for a blip");
        assert_eq!(lines(&dir.0.join("status-failed")), vec![made[0].clone(); blips as usize], "each blip on the one it made");
        assert_eq!(lines(&dir.0.join("uploads")).len(), 1, "its folder sent once, after it answered");
    }

    #[cfg(unix)]
    /// Unanswered [`STATUS_TRIES`] times in all before its command's start,
    /// never as many in a row (an answer between: still `starting`), it is
    /// never given up on: any answer starts the count over.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn any_status_answer_starts_the_count_of_blips_over() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        let script_lines = ["fail", "fail", "starting", "fail", "fail", "running"];
        assert!(script_lines.iter().filter(|s| **s == "fail").count() >= STATUS_TRIES as usize, "more blips in all than it tries in a row");
        assert!(script_lines.split(|s| *s != "fail").all(|run| run.len() < STATUS_TRIES as usize), "fewer in a row than it tries");
        std::fs::write(dir.0.join("status-script"), script_lines.join("\n") + "\n").unwrap();
        let mut run = job_run(&plugin, "cat hello.txt", pill_proto::JobSandbox::default());
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.fail_over, end.retry_fresh), (JobState::Done, Some(0), false, false), "{end:?} {}", seen.all());
        assert_eq!(seen.text(pill_proto::wire::JobStream::Stdout), "hello\n", "{}", seen.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1, "no fresh sandbox made");
        assert_eq!(lines(&dir.0.join("status-failed")), vec![made[0].clone(); 4], "each blip on the one it made");
        assert!(std::fs::read_to_string(dir.0.join("status-script")).unwrap().is_empty(), "every scripted answer asked for");
    }

    #[cfg(unix)]
    /// A job with less time left than another `status` look may take
    /// ([`CALL_WITHIN`] and the pause before it) gives up on a made
    /// sandbox that did not answer at its first blip, saying a fresh one
    /// may take it, rather than timing out on it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_short_job_gives_up_on_an_unanswered_sandbox_before_its_time_runs_out() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        let timeout_s = u32::try_from(CALL_WITHIN.as_secs()).unwrap() - 10;
        std::fs::write(dir.0.join("status-unanswered"), "").unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox { timeout_s: Some(timeout_s), ..pill_proto::JobSandbox::default() });
        run.folder = Some(archive);
        let started = Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert!(started.elapsed() < Duration::from_secs(u64::from(timeout_s)), "{:?}", started.elapsed());
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.timed_out), (JobState::Failed, true, true, false), "{end:?} {}", seen.all());
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.contains("answered 504") && why.ends_with("(too little time left to ask again)"), "{why}");
        let made = lines(&dir.0.join("made"));
        assert_eq!(lines(&dir.0.join("status-failed")), made, "asked once, never again");
        assert_eq!(lines(&dir.0.join("destroyed")), made, "the broken one is destroyed");
        assert!(lines(&dir.0.join("uploads")).is_empty(), "nothing sent to one never answering");
    }

    #[cfg(unix)]
    /// A sandbox the job was given never fails over: with as little time
    /// left as a short job's, a blip of its `status` before its command's
    /// start is asked again in place, never given up on (nor destroyed) for
    /// want of time. One made for it to keep is given up at once, as any
    /// made for a job, so a fresh one (with its own time) may take it.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_short_job_asks_a_given_sandboxs_status_again_in_place_and_gives_up_one_made_to_keep() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let timeout_s = u32::try_from(CALL_WITHIN.as_secs()).unwrap() - 10;
        // Given: never made for it.
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-given")).unwrap();
        std::fs::write(dir.0.join("status-unanswered"), "1").unwrap();
        let given = pill_proto::JobSandbox { sandbox: Some("sb-given".into()), timeout_s: Some(timeout_s), ..pill_proto::JobSandbox::default() };
        let (end, seen) = run_seen(&job_run(&plugin, "echo ran", given), no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Done, Some(0), false, false, false), "{end:?} {}", seen.all());
        assert_eq!(seen.text(pill_proto::wire::JobStream::Stdout), "ran\n", "{}", seen.all());
        assert_eq!(lines(&dir.0.join("status-failed")), ["sb-given"], "one blip, on the one given");
        assert!(lines(&dir.0.join("made")).is_empty(), "none made");
        assert!(lines(&dir.0.join("destroyed")).is_empty(), "the one given is never destroyed");
        std::fs::remove_file(dir.0.join("status-failed")).unwrap();

        // Made for it to keep.
        std::fs::write(dir.0.join("status-unanswered"), "1").unwrap();
        let kept = pill_proto::JobSandbox { keep: true, timeout_s: Some(timeout_s), ..pill_proto::JobSandbox::default() };
        let (end, seen) = run_seen(&job_run(&plugin, "echo never", kept), no_stop(), None).await;
        assert_eq!((end.state, end.exit_code, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Failed, None, true, true, true), "{end:?} {}", seen.all());
        assert!(end.reason.as_deref().unwrap_or_default().ends_with("(too little time left to ask again)"), "{end:?}");
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1, "one made here: a fresh one is its runner's to make");
        assert_eq!(lines(&dir.0.join("status-failed")), made, "one blip, on the one made");
        assert_eq!(lines(&dir.0.join("destroyed")), made, "nothing ran in it: not kept");
    }

    #[test]
    fn the_pause_between_status_looks_grows_after_each_blip_within_bounds() {
        let every = Duration::from_millis(100);
        assert_eq!(status_pause(every, 0), every);
        assert_eq!(status_pause(every, 1), every * 2);
        assert_eq!(status_pause(every, 2), every * 4);
        assert_eq!(status_pause(every, 100), Duration::from_secs(5), "at most 5 s");
        assert_eq!(status_pause(Duration::ZERO, 0), Duration::from_millis(10), "never less than 10 ms");
        assert_eq!(status_pause(Duration::from_secs(10), 1), Duration::from_secs(10), "never less than a look's own pause");
    }

    #[cfg(unix)]
    /// A sandbox made for a job to keep, unanswered before its start, is
    /// destroyed, never told as the one it keeps, and a fresh one may run
    /// its job; a sandbox the job was given (not made for it) is neither
    /// destroyed nor said to be worth a fresh one.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_sandbox_unanswered_before_its_start_may_be_replaced_by_a_fresh_one_and_a_given_one_never() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = small_archive(&dir.0);
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        std::fs::write(dir.0.join("upload-lost"), UPLOAD_PART_TRIES.to_string()).unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox { keep: true, ..pill_proto::JobSandbox::default() });
        run.folder = Some(archive.clone());
        let (on_kept, told) = kept_told();
        run.on_kept = Some(on_kept.clone());
        let (end, seen) = run_seen(&run, no_stop(), Some(&ledger)).await;
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Failed, true, true, true), "{end:?} {}", seen.all());
        assert!(told.lock().unwrap().is_empty(), "never told as the one it keeps");
        assert!(ledger.all().is_empty(), "{:?}", ledger.all());
        let made = lines(&dir.0.join("made"));
        assert_eq!(made.len(), 1);
        assert_eq!(lines(&dir.0.join("destroyed")), made, "a kept one broken before its start is destroyed");

        // Given it: the member's, left as it is.
        std::fs::write(dir.0.join("upload-lost"), UPLOAD_PART_TRIES.to_string()).unwrap();
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-given")).unwrap();
        let mut run = job_run(&plugin, "echo never", pill_proto::JobSandbox { sandbox: Some("sb-given".into()), ..pill_proto::JobSandbox::default() });
        run.folder = Some(archive);
        run.on_kept = Some(on_kept);
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let (reached, end) = run_in_reached(&run, "sb-given".into(), false, until, &|_, _| {}, no_stop(), Some(&ledger)).await;
        assert_eq!(reached, Reached::Neither, "{end:?}");
        assert_eq!((end.state, end.fail_over, end.retry_fresh, end.sandbox_destroyed), (JobState::Failed, false, false, false), "{end:?}");
        assert!(end.reason.clone().unwrap_or_default().contains("answered 504"), "{end:?}");
        assert_eq!(lines(&dir.0.join("destroyed")), made, "a sandbox given is never destroyed");
        assert!(dir.0.join("boxes").join("sb-given").is_dir());
        assert!(told.lock().unwrap().is_empty(), "nor told");
    }

    /// On Linux a look tells a zombie by `/proc` alone, never running `ps`;
    /// where there is no `/proc` (a Mac), `ps` is asked instead.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_look_on_linux_never_runs_ps() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir::Dir::new("no-ps");
        let bin = dir.0.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("ps"), "#!/bin/sh\n: > \"$(dirname \"$0\")/ps-ran\"\necho Z\n").unwrap();
        std::fs::set_permissions(bin.join("ps"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let d = dir.0.join("pill-job-p");
        std::fs::create_dir_all(&d).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let look = || {
            let out = std::process::Command::new("sh").arg("-c").arg(look_line(&d.to_string_lossy(), 0, 0, 1024)).env("PATH", &path).output().unwrap();
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let mut child = std::process::Command::new("sleep").arg("20").spawn().unwrap();
        std::fs::write(d.join("pid"), child.id().to_string()).unwrap();
        let seen = look();
        assert_eq!((seen["dead"].clone(), seen["done"].clone()), (json!(false), json!(false)), "{seen}");
        // Killed and not yet reaped: a zombie `kill -0` still finds, told
        // dead by `/proc` alone.
        let _ = child.kill();
        let pid = child.id();
        let mut zombie = false;
        for _ in 0..200 {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            if stat.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z')) {
                zombie = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(zombie, "the killed child is a zombie until it is reaped");
        let seen = look();
        assert_eq!((seen["dead"].clone(), seen["done"].clone()), (json!(true), json!(false)), "a zombie: {seen}");
        let _ = child.wait();
        let seen = look();
        assert_eq!(seen["dead"], json!(true), "{seen}");
        assert!(!bin.join("ps-ran").exists(), "ps never ran");
        let line = look_line("/tmp/x", 0, 0, 1);
        assert!(line.contains("if [ -r \"/proc/$p/stat\" ]; then [ \"$(sed 's/.*) //' \"/proc/$p/stat\" 2>/dev/null | cut -c1)\" = Z ]; else [ \"$(ps -o stat= -p \"$p\" 2>/dev/null | cut -c1)\" = Z ]; fi;"), "{line}");
    }

    /// What a sandbox paused while its disk grows says of a look.
    const PAUSED_LOOK: &str = r#"{"error":{"code":"sandbox_unresponsive","message":"the sandbox is paused while its disk grows; it resumes by itself"}}"#;

    fn unresponsive_notices(seen: &Seen) -> usize {
        seen.text(Stderr).matches("is busy/unresponsive; waiting for look to answer\n").count()
    }

    #[cfg(unix)]
    /// Looks that time out (124), meet a gateway's 504 or a sandbox paused
    /// a moment (its status `stopped` meanwhile) are waited for past a
    /// look's failing time, said once, and the command read on to its end.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn looks_a_busy_sandbox_cannot_answer_are_waited_for_past_their_failing_time() {
        let gateway = r#"{"error":{"code":"unavailable","message":"boat.dev answered 504 (gateway_timeout): upstream"}}"#;
        for (name, says, status) in [("timed-out", None, None), ("gateway", Some(gateway), None), ("paused", Some(PAUSED_LOOK), Some("stopped"))] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            std::fs::write(dir.0.join("flaky-looks"), "14").unwrap();
            if let Some(says) = says {
                std::fs::write(dir.0.join("flaky-says"), says).unwrap();
            }
            if let Some(status) = status {
                std::fs::write(dir.0.join("status-says"), status).unwrap();
            }
            let run = job_run(&plugin, "echo before; sleep 6; echo after", pill_proto::JobSandbox::default());
            let began = std::time::Instant::now();
            let (end, seen) = run_seen(&run, no_stop(), None).await;
            assert_eq!(end.state, JobState::Done, "{name}: {:?} {}", end.reason, seen.all());
            assert_eq!(seen.text(Stdout), "before\nafter\n", "{name}");
            assert_eq!(lines(&dir.0.join("flaked")).len(), 14, "{name}");
            assert_eq!(unresponsive_notices(&seen), 1, "{name}: {}", seen.all());
            assert!(began.elapsed() >= run.look_every * LOOKS_FAIL_FOR, "{name}: past a look's failing time: {:?}", began.elapsed());
        }
    }

    #[cfg(unix)]
    /// Looks that never answer again end the job, once waited for as long
    /// as a sandbox not ready is, and no longer than a bounded while; one
    /// whose sandbox says it stopped (not paused) ends as soon as it is
    /// asked.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn looks_that_never_answer_again_end_the_job_in_bounded_time() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("flaky-looks"), "").unwrap();
        let run = job_run(&plugin, "sleep 60", pill_proto::JobSandbox::default());
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(!end.fail_over, "the command started");
        let why = end.reason.clone().unwrap_or_default();
        assert!(why.starts_with("the sandbox stayed unresponsive for ") && why.ends_with("looking at the command exited 124: pill-sandbox-mock: the command ran past 57 s and was stopped"), "{why}");
        let not_ready_for = run.look_every * NOT_READY_FOR;
        assert!(began.elapsed() >= not_ready_for, "{:?}", began.elapsed());
        assert!(began.elapsed() < not_ready_for * 4, "bounded: {:?}", began.elapsed());
        assert_eq!(unresponsive_notices(&seen), 1, "{}", seen.all());
        assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")));

        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("flaky-looks"), "").unwrap();
        std::fs::write(dir.0.join("status-says"), "stopped").unwrap();
        let run = job_run(&plugin, "sleep 60", pill_proto::JobSandbox::default());
        let began = std::time::Instant::now();
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(end.reason.clone().unwrap_or_default().starts_with("the sandbox stopped while the command ran: "), "{end:?}");
        assert!(began.elapsed() < run.look_every * NOT_READY_FOR, "{:?}", began.elapsed());
        assert_eq!(unresponsive_notices(&seen), 0, "{}", seen.all());
    }

    /// What a plugin says of a look at a sandbox that is not there.
    const NOT_FOUND_LOOK: &str = r#"{"error":{"code":"not_found","message":"no such sandbox"}}"#;

    #[cfg(unix)]
    /// A look refused as not found ends the job at once where its status
    /// agrees; where its status says it runs, it is looked at again.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_look_refused_as_not_found_ends_the_job_only_once_its_status_agrees() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), NOT_FOUND_LOOK).unwrap();
        std::fs::write(dir.0.join("status-says"), "not_found").unwrap();
        let run = job_run(&plugin, "sleep 30", pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Failed, "{}", seen.all());
        assert!(end.reason.clone().unwrap_or_default().starts_with("the sandbox disappeared while the command ran: "), "{end:?}");
        assert_eq!(lines(&dir.0.join("refused")).len(), 1, "ended at its first refusal");

        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("not-ready"), NOT_FOUND_LOOK).unwrap();
        std::fs::write(dir.0.join("status-says"), "running").unwrap();
        let (refused, ready) = (dir.0.join("refused"), dir.0.join("not-ready"));
        let clear = tokio::spawn(async move {
            until_true(|| lines(&refused).len() >= 3).await;
            let _ = std::fs::remove_file(&ready);
        });
        let run = job_run(&plugin, "echo here", pill_proto::JobSandbox::default());
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        clear.await.unwrap();
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        assert_eq!(seen.text(Stdout), "here\n");
        assert!(lines(&dir.0.join("refused")).len() >= 3);
        assert!(lines(&dir.0.join("said-states")).iter().all(|s| s == "running"));
    }

    /// The sizes a pull's reads asked for, in order.
    fn read_sizes(dir: &Path) -> Vec<usize> {
        lines(&dir.join("reads")).iter().map(|l| l.split("head -c ").nth(1).and_then(|n| n.split_whitespace().next()).unwrap().parse().unwrap()).collect()
    }

    #[cfg(unix)]
    /// A pull's reads its sandbox does not answer are asked again, for
    /// less, after a pause, and grow back to the most once they answer; a
    /// sandbox stopped or gone ends it at once. A command that exited is
    /// never ended again, in a sandbox destroyed; one kept has its files
    /// dropped once.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reads_of_a_pull_not_answered_are_asked_again_and_grow_back() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("flaky-reads"), "3").unwrap();
        let mut run = pulling(&plugin, "head -c 400000 /dev/urandom > out.bin", &["out.bin"]);
        run.read_most = 64 * 1024;
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        let asked = read_sizes(&dir.0);
        assert_eq!(asked[..6], [65536, 32768, 16384, 16384, 32768, 65536], "{asked:?}");
        assert!(asked[6..asked.len() - 1].iter().all(|n| *n == 65536), "grown back to the most: {asked:?}");
        assert_eq!(lines(&dir.0.join("flaked")).len(), 3);
        assert!(lines(&dir.0.join("ended")).is_empty(), "exited: never ended");

        for (state, said) in [("stopped", "its sandbox stopped while they were read"), ("not_found", "its sandbox disappeared while they were read")] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            std::fs::write(dir.0.join("flaky-reads"), "").unwrap();
            std::fs::write(dir.0.join("status-says"), state).unwrap();
            let run = pulling(&plugin, "echo x > out.txt", &["out.txt"]);
            let (end, seen) = run_seen(&run, no_stop(), None).await;
            assert_eq!((end.state, end.exit_code), (JobState::Failed, Some(0)), "{state}: {}", seen.all());
            assert!(end.reason.clone().unwrap_or_default().contains(said), "{state}: {end:?}");
            assert_eq!(lines(&dir.0.join("reads")).len(), 1, "{state}: never asked again");
            assert!(lines(&dir.0.join("ended")).is_empty(), "{state}: its command had exited");
            assert_eq!(lines(&dir.0.join("destroyed")), lines(&dir.0.join("made")), "{state}");
        }

        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        std::fs::write(dir.0.join("flaky-reads"), "").unwrap();
        std::fs::write(dir.0.join("status-says"), "not_found").unwrap();
        let mut run = pulling(&plugin, "echo x > out.txt", &["out.txt"]);
        run.asked.keep = true;
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!((end.state, end.exit_code), (JobState::Failed, Some(0)), "{}", seen.all());
        assert_eq!(lines(&dir.0.join("ended")).len(), 1, "a kept sandbox's job files are dropped once");
        assert!(lines(&dir.0.join("destroyed")).is_empty());
    }

    #[cfg(unix)]
    /// Every `exec` a job runs is told its time, as its plugin's own
    /// timeout must end before the hub's.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_exec_of_a_job_is_told_its_time() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let archive = tgz(&dir.0.join("a.tgz"), &["a.txt"]);
        let mut run = pulling(&plugin, "cat a.txt > out.txt", &["out.txt"]);
        run.folder = Some(archive);
        let (end, seen) = run_seen(&run, no_stop(), None).await;
        assert_eq!(end.state, JobState::Done, "{:?} {}", end.reason, seen.all());
        let mut told = lines(&dir.0.join("exec-timeouts"));
        assert!(told.len() >= 5 && told.iter().all(|t| t.parse::<u64>().is_ok_and(|t| t >= 1)), "{told:?}");
        // Each piece sent is told its own time ([`UPLOAD_PART_WITHIN`]),
        // told apart from every other `exec`'s by where it is noted, as
        // the two times may be the same.
        let uploads = lines(&dir.0.join("upload-timeouts"));
        assert!(!uploads.is_empty() && uploads.iter().all(|t| *t == UPLOAD_PART_WITHIN.as_secs().to_string()), "{uploads:?}");
        for sent in &uploads {
            let at = told.iter().position(|t| t == sent).unwrap_or_else(|| panic!("a piece's time ({sent}) is not among those told: {told:?}"));
            told.remove(at);
        }
        for within in [UPLOAD_WITHIN, EXEC_WITHIN] {
            assert!(told.contains(&within.as_secs().to_string()), "{within:?}: {told:?}");
        }
    }

    #[cfg(unix)]
    /// `exec_in` is told its time, and destroying says truly whether the
    /// sandbox was there: one gone, whose idempotent `destroy` answers as
    /// if it destroyed it, was not.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn destroying_says_truly_whether_the_sandbox_was_there() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let sandboxes = Sandboxes::new(keys);
        let provider = mock_provider(&plugin);
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-here")).unwrap();
        let (code, out, _) = sandboxes.exec_in(&provider, "sb-here", &["echo", "hi"], None, Duration::from_secs(42)).await.unwrap();
        assert_eq!((code, out.as_str()), (Some(0), "hi\n"));
        assert_eq!(lines(&dir.0.join("exec-timeouts")), ["42"]);
        assert_eq!(sandboxes.destroy_gone_ok(&provider, "sb-here").await, Ok(true));
        assert_eq!(sandboxes.destroy_gone_ok(&provider, "sb-here").await, Ok(false));
        assert_eq!(lines(&dir.0.join("destroyed")), ["sb-here", "sb-here"], "destroyed once each time");
    }

    #[cfg(unix)]
    /// m6: destroying fast asks no `status` first (one that hangs never
    /// holds a thread's sandbox let go): a sandbox there is said destroyed
    /// (`Ok(true)`), one its `destroy` says is `not_found` not there
    /// (`Ok(false)`, never an error), and any other failure is one.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn destroying_fast_asks_no_status_and_takes_not_found_as_gone() {
        const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
echo "$c" >> "$here/calls"
case "$c" in
describe) echo '{"api":1,"name":"Mock","fields":{}}' ;;
status) exec sleep 30 ;;
destroy) shift; if [ -f "$here/fail-destroy" ]; then echo '{"error":{"code":"busy","message":"try later"}}'; exit 1; fi
  if [ -d "$root/$1" ]; then rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}"; else echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; fi ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
        let (dir, plugin) = script("pill-sandbox-fast", PLUGIN);
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let sandboxes = Sandboxes::new(keys);
        let provider = mock_provider(&plugin);
        std::fs::create_dir_all(dir.0.join("boxes").join("sb-here")).unwrap();
        let since = Instant::now();
        assert_eq!(sandboxes.destroy_gone_ok_fast(&provider, "sb-here").await, Ok(true));
        assert_eq!(sandboxes.destroy_gone_ok_fast(&provider, "sb-here").await, Ok(false), "not_found: gone, not there");
        std::fs::write(dir.0.join("fail-destroy"), "").unwrap();
        let failed = sandboxes.destroy_gone_ok_fast(&provider, "sb-here").await;
        assert!(failed.is_err(), "{failed:?}");
        assert!(since.elapsed() < Duration::from_secs(20), "never held by a status that hangs");
        let calls = lines(&dir.0.join("calls"));
        assert!(!calls.iter().any(|c| c == "status"), "{calls:?}");
        assert_eq!(calls.iter().filter(|c| *c == "destroy").count(), 3, "{calls:?}");
    }

    /// What may pass and what never does, as a call to a job's sandbox
    /// failed: a sandbox paused until it is resumed (E2B's) is never taken
    /// for one that resumes by itself (boat.dev's, its disk full).
    #[test]
    fn a_calls_trouble_is_told_apart() {
        let called = |code: i32, stdout: &str, stderr: &str| Called { code: Some(code), stdout: stdout.into(), stderr: stderr.into(), out: serde_json::from_str(stdout).unwrap_or(Value::Null), leaked: false };
        let error = |code: &str, message: &str| json!({ "error": { "code": code, "message": message } }).to_string();
        let none = Trouble::default();
        let unresponsive = Trouble { unresponsive: true, pausing: false };
        let e2b = "E2B's sandbox sbx_1 is paused: resume it first";
        let disk = "boat.dev answered 504 (sandbox_unresponsive): This sandbox is paused: the disk of its server is full. It resumes by itself when space is free.";
        let cases: Vec<(&str, Called, Trouble)> = vec![
            ("e2b paused, coded", called(1, &error("sandbox_paused", e2b), ""), none),
            ("e2b paused, uncoded", called(1, &error("", e2b), ""), none),
            ("e2b paused, said on stderr", called(1, "", e2b), none),
            ("boat disk full", called(1, &error("sandbox_unresponsive", disk), ""), Trouble { unresponsive: true, pausing: true }),
            ("boat disk full, uncoded", called(1, "", "This sandbox is paused: the disk of its server is full"), Trouble { unresponsive: false, pausing: true }),
            ("exit 124", called(124, "", "pill-sandbox-boat: the command ran past 49 s and was stopped"), unresponsive),
            ("a gateway's 504", called(1, &error("gateway", "boat.dev answered 504 (gateway_timeout): upstream"), ""), unresponsive),
            ("no answer within", called(1, &error("network", "boat.dev: no answer within 57 s"), ""), unresponsive),
            // `sandbox-sdk`'s `network`: no answer at all.
            ("connection refused", called(1, &error("network", "boat.dev could not be reached: client error (Connect): tcp connect error: Connection refused (os error 111)"), ""), unresponsive),
            ("a name not looked up", called(1, &error("network", "boat.dev could not be reached: client error (Connect): dns error: failed to lookup address information: Temporary failure in name resolution"), ""), unresponsive),
            ("an answer cut", called(1, &error("network", "boat.dev could not be reached: the answer could not be read: error reading a body from connection"), ""), unresponsive),
            ("network, the mock's words", called(1, &error("network", "the provider could not be reached"), ""), unresponsive),
            // boat.dev's own host failed (its certificate expired): another may not.
            ("boat's host failed", called(1, &error("host_failed", "boat.dev answered 500 (host_failed): certificate has expired"), ""), unresponsive),
            // Never sent: the same for every sandbox and try.
            ("network, not an address", called(1, &error("network", "boat.dev could not be reached: not an address: invalid uri character"), ""), none),
            ("network, request not made", called(1, &error("network", "boat.dev could not be reached: the request could not be made: invalid header value"), ""), none),
            ("connection refused, said but coded for good", called(1, &error("unauthorized", "Connection refused"), ""), none),
            ("a command's own failure", called(2, "", "grep: no such file"), none),
        ];
        for (name, called, trouble) in cases {
            assert_eq!(Trouble::of_called(&called), trouble, "{name}");
        }
        for code in PERMANENT_CODES {
            // Never asked again, whatever its words say.
            let c = called(1, &error(code, "boat.dev answered 504: the sandbox is paused while its disk grows; it resumes by itself"), "");
            assert_eq!(Trouble::of_called(&c), none, "{code}");
            assert!(!Trouble::of_called(&c).transient(), "{code}");
        }
        assert!(Trouble::of_called(&called(1, &error("host_failed", "boat.dev answered 500 (host_failed): certificate has expired"), "")).transient());
        assert_eq!(Trouble::of_unanswered("pill-sandbox-boat exec did not answer within 60 s"), unresponsive);
        assert_eq!(Trouble::of_unanswered("boat.dev: no answer within 3 s"), unresponsive);
        assert_eq!(Trouble::of_unanswered(e2b), none);
        assert_eq!(Trouble::of_unanswered("pill-sandbox-boat could not be run: No such file or directory"), none);
        assert!(!says_self_resuming_pause("The sandbox is paused; it resumes when you resume it"));
        assert!(says_self_resuming_pause("Sandbox is paused (504) while it resizes"));
    }

    // ------------------------------------------- reattach after a restart

    /// What one hub shows of a job's log read from `from` up to byte
    /// `upto` in looks of `look` bytes, as [`drive_looks`] reads it (each
    /// look marked, fed, skipped where shown before, redacted); `last`: the
    /// rest held back shown too (the job ended). Its shown stdout and
    /// stderr, and where a hub that stops now reads on from.
    fn read_log(log: &[u8], hidden: &[String], from: &ReadFrom, upto: usize, look: usize, last: bool) -> (String, String, ReadFrom) {
        use pill_proto::wire::JobStream::*;
        let mut decoder = LogDecoder::resumed(&from.log_state);
        let mut progress = ReadProgress::from(from);
        let (mut out, mut err) = (Redactor::new(hidden), Redactor::new(hidden));
        let (mut shown_out, mut shown_err) = (String::new(), String::new());
        let mut at = from.log_at as usize;
        let mut read = from.clone();
        while at < upto {
            let n = look.min(upto - at);
            progress.mark(at as u64, &decoder);
            let _ = decoder.feed_coalesced(at as u64, &log[at..at + n], |stream, bytes| {
                let bytes = progress.take(stream, bytes);
                match stream {
                    Stdout => shown_out.push_str(&out.push(bytes, false)),
                    Stderr => shown_err.push_str(&err.push(bytes, false)),
                }
            });
            at += n;
            read = progress.read_from(out.held_len(), err.held_len(), 0, 0);
        }
        if last {
            shown_out.push_str(&out.push(&[], true));
            shown_err.push_str(&err.push(&[], true));
        }
        (shown_out, shown_err, read)
    }

    /// #39173: a job's log read again from where a hub that stopped left it
    /// ([`ReadFrom`]), wherever its last look ended (inside a frame's header
    /// or its bytes, or inside a secret split over frames and looks), shows
    /// each byte once, in order, and never a secret nor a part of one: as
    /// one hub reading all of it would. Nothing held back is kept: it is
    /// read again.
    #[test]
    fn a_log_read_again_where_a_restart_left_it_shows_each_byte_once_and_never_a_secret() {
        let secret = "s3cr3t-0123456789".to_owned();
        let hidden = vec![secret.clone()];
        let log = frames(&[(b'O', "hello "), (b'O', "s3cr3t-"), (b'E', "warn: s3c"), (b'O', "0123"), (b'E', "r3t-0123456789\n"), (b'O', "456789 tail\n"), (b'O', ""), (b'E', "end\n")]);
        let (whole_out, whole_err, _) = read_log(&log, &hidden, &ReadFrom::default(), log.len(), log.len(), true);
        assert_eq!(whole_out, format!("hello {REDACTED} tail\n"));
        assert_eq!(whole_err, format!("warn: {REDACTED}\nend\n"));
        for look in [1, 2, 3, 5, 7, 13, 64] {
            for cut in 0..=log.len() {
                let (out1, err1, from) = read_log(&log, &hidden, &ReadFrom::default(), cut, look, false);
                // Kept as the journal keeps it: never a byte of the job's.
                let kept = serde_json::to_string(&from).unwrap();
                let back: ReadFrom = serde_json::from_str(&kept).unwrap();
                assert_eq!(back, from);
                for part in ["s3c", "r3t", "0123", "hello", "warn"] {
                    assert!(!kept.contains(part), "look {look}, cut {cut}: {kept}");
                }
                let (out2, err2, _) = read_log(&log, &hidden, &back, log.len(), look, true);
                assert_eq!(format!("{out1}{out2}"), whole_out, "look {look}, cut {cut}: {from:?}");
                assert_eq!(format!("{err1}{err2}"), whole_err, "look {look}, cut {cut}: {from:?}");
                // A second restart, right where the first one read on from.
                let (out3, err3, again) = read_log(&log, &hidden, &back, cut.max(from.log_at as usize), look, false);
                let (out4, err4, _) = read_log(&log, &hidden, &again, log.len(), look, true);
                assert_eq!(format!("{out1}{out3}{out4}"), whole_out, "look {look}, cut {cut}, twice");
                assert_eq!(format!("{err1}{err3}{err4}"), whole_err, "look {look}, cut {cut}, twice");
                for shown in [&out1, &out2, &err1, &err2, &out3, &err3] {
                    assert!(!shown.contains("s3cr3t-0") && !shown.contains("0123456789"), "look {look}, cut {cut}: {shown:?}");
                }
            }
        }
    }

    /// So is a sandbox's own token, and a link's key, with no secret to
    /// hide: neither is shown in part, nor lost, over a restart.
    #[test]
    fn a_log_read_again_after_a_restart_never_shows_a_sandboxs_token() {
        let token = box_token();
        let (a, b) = token.split_at(20);
        let log = frames(&[(b'O', "x ASCII_"), (b'E', "at h?_tok"), (b'O', &format!("TOKEN={a}")), (b'E', "en=k3y"), (b'O', b), (b'E', "-0 ok\n"), (b'O', "\ndone\n")]);
        for look in [1, 3, 16, 64] {
            for cut in 0..=log.len() {
                let (out1, err1, from) = read_log(&log, &[], &ReadFrom::default(), cut, look, false);
                let (out2, err2, _) = read_log(&log, &[], &from, log.len(), look, true);
                assert_eq!(format!("{out1}{out2}"), "x ASCII_TOKEN=[redacted]\ndone\n", "look {look}, cut {cut}");
                assert_eq!(format!("{err1}{err2}"), "at h?_token=[redacted] ok\n", "look {look}, cut {cut}");
            }
        }
    }

    /// #39173: where a job runs with no log (no muxer, or a sandbox's tools
    /// from before one), its stdout and stderr are read on from where each
    /// showed all but what it held back, so nothing is shown twice and a
    /// secret split over the restart is never shown in part.
    #[test]
    fn a_jobs_streams_read_again_where_a_restart_left_them_show_each_byte_once() {
        let secret = "s3cr3t-0123456789".to_owned();
        let hidden = vec![secret.clone()];
        let out_file = format!("one s3cr3t-0123 {secret} two\n");
        let read = |file: &str, from: u64, upto: usize, look: usize, last: bool| -> (String, u64) {
            let mut r = Redactor::new(&hidden);
            let (mut shown, mut at) = (String::new(), from as usize);
            while at < upto {
                let n = look.min(upto - at);
                shown.push_str(&r.push(&file.as_bytes()[at..at + n], false));
                at += n;
            }
            let mut progress = ReadProgress::from(&ReadFrom { out_at: from, ..ReadFrom::default() });
            let resume = progress.read_from(r.held_len(), 0, at as u64, 0).out_at;
            if last {
                shown.push_str(&r.push(&[], true));
            }
            (shown, resume)
        };
        let (whole, _) = read(&out_file, 0, out_file.len(), out_file.len(), true);
        assert_eq!(whole, format!("one s3cr3t-0123 {REDACTED} two\n"));
        for look in [1, 3, 8] {
            for cut in 0..=out_file.len() {
                let (first, resume) = read(&out_file, 0, cut, look, false);
                assert!(resume <= cut as u64);
                let (rest, _) = read(&out_file, resume, out_file.len(), look, true);
                assert_eq!(format!("{first}{rest}"), whole, "look {look}, cut {cut}");
                assert!(!first.contains("s3cr3t-0123456789"));
            }
        }
    }

    /// A decoder's point in a log is kept and taken back whole, wherever it
    /// stands; one that cannot be starts at a frame.
    #[test]
    fn a_log_decoders_point_is_kept_and_taken_back() {
        let log = frames(&[(b'O', "abc"), (b'E', "de")]);
        for cut in 0..=log.len() {
            let mut d = LogDecoder::default();
            let mut first = Vec::new();
            d.feed(0, &log[..cut], |s, b| first.push((s, b.to_vec()))).unwrap();
            let kept: LogResume = serde_json::from_str(&serde_json::to_string(&d.resume_point()).unwrap()).unwrap();
            let mut again = LogDecoder::resumed(&kept);
            let mut rest = Vec::new();
            again.feed(cut as u64, &log[cut..], |s, b| rest.push((s, b.to_vec()))).unwrap();
            let all: Vec<u8> = first.iter().chain(&rest).flat_map(|(_, b)| b.clone()).collect();
            assert_eq!(all, b"abcde", "cut {cut}");
        }
        assert!(matches!(LogDecoder::resumed(&LogResume::Header { head: vec![b'O'; 9] }).resume_point(), LogResume::Header { head } if head.is_empty()));
        assert_eq!(LogDecoder::resumed(&LogResume::Broken).resume_point(), LogResume::Broken);
    }

    /// The hub's journal of jobs it runs holds no secret: what a job is
    /// given, its provider's key and what it printed are never in it.
    #[test]
    fn the_journal_of_running_jobs_is_kept_whole_and_holds_no_secret() {
        let dir = tempdir::Dir::new("active-journal");
        let journal = ActiveJobs::new(dir.0.join("sandbox-active-jobs.json"));
        let entry = |job: &str| ActiveJob { job: job.into(), provider_id: "sbx_01JD0000000000000000000003".into(), sandbox_id: "sb-1".into(), made: true, keep: false, state_dir: "/tmp".into(), phase: ActivePhase::Running, deadline_epoch_ms: 5, node_id: None, isolated: false, project: None, receipt: None, git: None, read: ReadFrom::default(), exited: None };
        journal.put(entry("job_a"));
        journal.put(entry("job_b"));
        journal.update("job_a", |a| a.read.log_at = 42);
        journal.update("job_none", |a| a.read.log_at = 7);
        assert_eq!(journal.get("job_a").unwrap().read.log_at, 42);
        assert_eq!(ActiveJobs::new(dir.0.join("sandbox-active-jobs.json")).all().len(), 2, "read again by a hub that starts again");
        journal.remove("job_a");
        assert_eq!(journal.all().iter().map(|a| a.job.as_str()).collect::<Vec<_>>(), ["job_b"]);
        let text = std::fs::read_to_string(dir.0.join("sandbox-active-jobs.json")).unwrap();
        assert!(!text.contains(SECRET));
        assert!(std::fs::read_dir(&dir.0).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")), "no file of its own left");
    }

    /// A job's run, noted in a journal in `dir`, its output seen: on a task
    /// of its own, so a test can stop it as a hub's crash stops it.
    fn noted_run(run: &mut JobRun, dir: &Path) -> Arc<ActiveJobs> {
        let journal = Arc::new(ActiveJobs::new(dir.join("sandbox-active-jobs.json")));
        let entry = ActiveJob { job: run.job.clone(), provider_id: run.provider_id.clone(), sandbox_id: String::new(), made: false, keep: run.asked.keep, state_dir: run.state_dir.clone(), phase: ActivePhase::Running, deadline_epoch_ms: 0, node_id: None, isolated: false, project: None, receipt: None, git: None, read: ReadFrom::default(), exited: None };
        run.active = Some(ActiveRun { journal: journal.clone(), entry, read_to: None, flush: None });
        journal
    }

    /// Waits until `f`, for a while.
    async fn until(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..600 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never: {what}");
    }

    #[cfg(unix)]
    /// #39173: a job whose hub stopped mid-run (a crash: nothing said,
    /// nothing cleaned up) is found again in its sandbox by the next one,
    /// from its journal: what it printed is read on from where it was,
    /// nothing shown twice, nothing lost, a secret split over the restart
    /// never shown in part; it ends as it would have, its sandbox made for
    /// it destroyed. With a log and without one alike.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_reattached_after_its_hub_stopped_reads_on_once_and_ends_as_it_would_have() {
        use pill_proto::wire::JobStream::*;
        for muxed in [true, false] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            if !muxed {
                no_muxers(&dir.0, true);
                std::fs::write(dir.0.join("no-muxer"), "").unwrap();
            }
            let gate = dir.0.join("gate");
            std::fs::write(&gate, "").unwrap();
            let (head, tail) = SECRET.split_at(9);
            let command = format!("i=0; while [ $i -lt 50 ]; do echo \"line $i\"; i=$((i+1)); done; printf 'key %s' '{head}'; echo warned >&2; {}; printf '%s done\\n' '{tail}'; echo bye >&2", held_while_gate(&gate));
            let mut run = job_run(&plugin, &command, pill_proto::JobSandbox::default());
            let journal = noted_run(&mut run, &dir.0);
            let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
            let seen = Seen::default();
            let first = {
                let (run, into, ledger) = (run.clone(), seen.clone(), Ledger::new(dir.0.join("sandbox-jobs.json")));
                tokio::spawn(async move {
                    let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
                    let id = create_sandbox(&run).await.unwrap();
                    note_made(&ledger, &run, &id);
                    run_in_reached(&run, id, true, job_deadline(&run.asked), &printed, no_stop(), Some(&ledger)).await
                })
            };
            until("it printed its half of the key, and its journal read past it", || seen.text(Stderr).contains("warned") && journal.get(&run.job).is_some_and(|a| a.read != ReadFrom::default())).await;
            // The hub stops at once.
            first.abort();
            let _ = first.await;
            let before = seen.text(Stdout);
            assert!(!before.contains(head), "never a part of a secret: {before}");
            let noted = journal.get(&run.job).expect("noted while it runs");
            assert_eq!((noted.phase, noted.made, noted.sandbox_id.is_empty()), (ActivePhase::Running, true, false), "{noted:?}");
            assert!(!std::fs::read_to_string(dir.0.join("sandbox-active-jobs.json")).unwrap().contains(head));
            // The next hub reattaches; the job goes on and ends.
            let after = Seen::default();
            let into = after.clone();
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            std::fs::remove_file(&gate).unwrap();
            let (reached, end) = reattach_in_reached(&run, &noted, job_deadline(&run.asked), &printed, no_stop(), Some(&ledger)).await;
            assert_eq!((end.state, end.exit_code, reached), (pill_proto::JobState::Done, Some(0), Reached::Started), "{}", after.all());
            let lines: String = (0..50).map(|i| format!("line {i}\n")).collect();
            assert_eq!(format!("{before}{}", after.text(Stdout)), format!("{lines}key {REDACTED} done\n"), "muxed {muxed}");
            let errs = format!("{}{}", seen.text(Stderr), after.text(Stderr));
            assert_eq!(errs.matches("warned\n").count(), 1, "{errs}");
            assert_eq!(errs.matches("bye\n").count(), 1, "{errs}");
            assert!(after.text(Stderr).contains(&format!("sandbox: hub restarted; reattached to {} on Mock", noted.sandbox_id)), "{}", after.all());
            assert!(!errs.contains(head) && !errs.contains(tail));
            assert_eq!(lines_of(&dir.0.join("destroyed")), std::slice::from_ref(&noted.sandbox_id), "made for it: destroyed as it ends");
            assert_eq!(journal.get(&run.job).and_then(|a| a.exited), Some(0), "its exit noted before its files were dropped");
            assert!(ledger.all().is_empty());
        }
    }

    /// #39173 Review 2 notes: all a job printed is written to the hub's
    /// disk (its runner's `flush`) before its exit is noted in the journal,
    /// so a hub that stops right after ends it with the last of its output;
    /// and a job that exited 0 whose files could not be brought back has
    /// that exit noted too (its phase never handing them on), so a hub that
    /// restarts keeps its exit 0 and receipt.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_jobs_output_is_flushed_before_its_exit_is_noted_and_a_failed_pull_notes_exit_0() {
        use pill_proto::wire::JobStream::*;
        for pulled in [false, true] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            let asked = if pulled { pill_proto::JobSandbox { pull: Some(pill_proto::sandbox_jobs::JobPull { paths: vec!["dist".into()], to: None }), ..pill_proto::JobSandbox::default() } } else { pill_proto::JobSandbox::default() };
            let mut run = job_run(&plugin, "echo first; echo last-words", asked);
            // Nowhere on the hub to keep what it brings back: its pull fails.
            run.pull_to = None;
            let journal = noted_run(&mut run, &dir.0);
            let seen = Seen::default();
            // At each flush: the exit noted by then, and all it printed.
            type AtFlush = Arc<Mutex<Vec<(Option<i32>, String)>>>;
            let at_flush: AtFlush = Arc::default();
            let flush: FlushSink = {
                let (journal, job, seen, at_flush) = (journal.clone(), run.job.clone(), seen.clone(), at_flush.clone());
                Arc::new(move || {
                    let (journal, job, seen, at_flush) = (journal.clone(), job.clone(), seen.clone(), at_flush.clone());
                    Box::pin(async move {
                        let exited = tokio::task::spawn_blocking(move || journal.get(&job).and_then(|a| a.exited)).await.unwrap();
                        at_flush.lock().unwrap().push((exited, seen.text(Stdout)));
                    })
                })
            };
            run.active.as_mut().unwrap().flush = Some(flush);
            let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
            let into = seen.clone();
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            let id = create_sandbox(&run).await.unwrap();
            note_made(&ledger, &run, &id);
            let (_, end) = run_in_reached(&run, id, true, job_deadline(&run.asked), &printed, no_stop(), Some(&ledger)).await;
            let want = if pulled { pill_proto::JobState::Failed } else { pill_proto::JobState::Done };
            assert_eq!((end.state, end.exit_code), (want, Some(0)), "pulled {pulled}: {}", seen.all());
            assert_eq!(*at_flush.lock().unwrap(), [(None, "first\nlast-words\n".to_owned())], "pulled {pulled}: flushed once, all it printed, before its exit was noted");
            let noted = journal.get(&run.job).expect("noted until its end is recorded");
            assert_eq!((noted.exited, noted.phase), (Some(0), ActivePhase::Running), "pulled {pulled}");
        }
    }

    fn held_while_gate(gate: &Path) -> String {
        format!("while [ -e '{}' ]; do sleep 0.05; done", gate.display())
    }

    fn lines_of(path: &Path) -> Vec<String> {
        lines(path)
    }

    #[cfg(unix)]
    /// #39173: a job its hub came back to past its deadline is looked at
    /// once: one that exited meanwhile ends as it did (exit 0: done, what it
    /// printed read whole); one still running is out of time, ended there.
    /// A sandbox the job was given (kept, reused) is never destroyed for it:
    /// its command's files are dropped there either way.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_reattached_past_its_deadline_ends_as_it_exited_or_out_of_time() {
        for exited in [true, false] {
            let (dir, plugin) = script("pill-sandbox-mock", MOCK);
            let gate = dir.0.join("gate");
            std::fs::write(&gate, "").unwrap();
            std::fs::create_dir_all(dir.0.join("boxes/sb-kept")).unwrap();
            let asked = pill_proto::JobSandbox { sandbox: Some("sb-kept".into()), ..pill_proto::JobSandbox::default() };
            let mut run = job_run(&plugin, &format!("echo started; {}; echo finished", held_while_gate(&gate)), asked);
            let journal = noted_run(&mut run, &dir.0);
            let seen = Seen::default();
            let first = {
                let (run, into) = (run.clone(), seen.clone());
                tokio::spawn(async move {
                    let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
                    run_in_reached(&run, "sb-kept".into(), false, job_deadline(&run.asked), &printed, no_stop(), None).await
                })
            };
            until("it started", || seen.text(pill_proto::wire::JobStream::Stdout).contains("started")).await;
            first.abort();
            let _ = first.await;
            let job_dir = PathBuf::from(&run.state_dir).join(format!("pill-job-{}", run.job));
            if exited {
                std::fs::remove_file(&gate).unwrap();
                until("it exited", || job_dir.join("exit").exists()).await;
            }
            // Its deadline passed while no hub ran.
            journal.update(&run.job, |a| a.deadline_epoch_ms = crate::job_output::now_ms() - 1_000);
            let noted = journal.get(&run.job).unwrap();
            let after = Seen::default();
            let into = after.clone();
            let printed = move |stream: pill_proto::wire::JobStream, text: String| into.0.lock().unwrap().push((stream, text));
            let until_now = tokio::time::Instant::now();
            let (_, end) = reattach_in_reached(&run, &noted, until_now, &printed, no_stop(), None).await;
            if exited {
                assert_eq!((end.state, end.exit_code, end.timed_out), (pill_proto::JobState::Done, Some(0), false), "{}", after.all());
                assert_eq!(after.text(pill_proto::wire::JobStream::Stdout), "finished\n");
            } else {
                assert_eq!((end.state, end.timed_out), (pill_proto::JobState::Failed, true), "{}", after.all());
                assert!(end.reason.as_deref().unwrap_or_default().contains("ran past its"), "{end:?}");
                std::fs::remove_file(&gate).unwrap();
            }
            assert!(!job_dir.exists(), "its files dropped in the sandbox it outlives");
            assert!(dir.0.join("boxes/sb-kept").is_dir(), "a sandbox it was given is never destroyed for it");
            assert!(lines(&dir.0.join("destroyed")).is_empty());
        }
    }

    #[cfg(unix)]
    /// #39173: a hub that starts again destroys what jobs left but the
    /// sandboxes it is told to skip (a job reattached to, or kept by one
    /// that started its command); a doomed one is destroyed all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn leftovers_are_destroyed_but_those_skipped() {
        let (dir, plugin) = script("pill-sandbox-mock", MOCK);
        for id in ["sb-live", "sb-orphan", "sb-doomed"] {
            std::fs::create_dir_all(dir.0.join("boxes").join(id)).unwrap();
        }
        let ledger = Ledger::new(dir.0.join("sandbox-jobs.json"));
        let provider = mock_provider(&plugin);
        let on = provider.id.to_string();
        ledger.add(Leased { provider: on.clone(), sandbox: "sb-live".into(), job: "job_a".into(), doomed: false, kept: false });
        ledger.add(Leased { provider: on.clone(), sandbox: "sb-orphan".into(), job: "job_b".into(), doomed: false, kept: true });
        ledger.add(Leased { provider: on.clone(), sandbox: "sb-doomed".into(), job: "job_c".into(), doomed: true, kept: false });
        let skip: std::collections::HashSet<(String, String)> = [(on.clone(), "sb-live".to_owned()), (on.clone(), "sb-doomed".to_owned())].into_iter().collect();
        let keys = Arc::new(Keys::open(&dir.0.join("keys.db"), &dir.0.join("local.key")).unwrap());
        let destroyed = destroy_leftovers_skipping(&Sandboxes::new(keys), &[provider], &ledger, false, &skip).await;
        let mut gone: Vec<String> = destroyed.into_iter().map(|l| l.sandbox).collect();
        gone.sort();
        assert_eq!(gone, ["sb-doomed", "sb-orphan"]);
        assert_eq!(ledger.all().iter().map(|l| l.sandbox.as_str()).collect::<Vec<_>>(), ["sb-live"]);
        assert!(dir.0.join("boxes/sb-live").is_dir());
    }
}
