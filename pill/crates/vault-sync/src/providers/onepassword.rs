//! 1Password (VS-2B), through the official `op` CLI (v2, at least
//! [`OP_MIN_VERSION`]), in two modes:
//!
//! - **Service account** (`settings.mode = "service_account"`, the default
//!   when the source has a credential): on the hub, 24/7. The credential is
//!   the account's token (`ops_...`), or a JSON object carrying it as
//!   `service_account_token` (or `token`); it reaches `op` in its
//!   environment alone (`OP_SERVICE_ACCOUNT_TOKEN`), never on its argument
//!   list, standard input, a file or a log. A credential that is there but
//!   is no token is refused (`bad_credential`), never run as the desktop
//!   app. A stray Connect server's token in the inherited environment is
//!   taken out, so it never wins over it. A service account must name the
//!   vault of every item it reads or writes (`--vault`).
//! - **Desktop** (`settings.mode = "desktop"`, the default with no
//!   credential): on the owner's machine, through the signed-in `op` and the
//!   1Password app's integration (Touch ID / Windows Hello), optionally for
//!   one `settings.account` (`--account`). A service account token in the
//!   inherited environment is taken out, so it never hijacks the person's
//!   own sign-in.
//!
//! What it runs:
//! - **Pull**: `op item list --categories Login`, then (`mirror`) the
//!   details of every listed item in scope in one more run, those entries
//!   piped to `op item get -` (never one run per item, never an item out of
//!   scope). `jit_metadata` stops at the list: no secret is read. A listed
//!   item whose details did not come back (or output cut at its bound)
//!   makes the pull incomplete, so nothing is taken as deleted.
//! - **Revision**: an item's 1Password `version` and the id of its vault
//!   (`op:v7@<vault id>`). The version moves with every edit upstream; a
//!   write-back applies only while it is still the request's
//!   `base_revision` (its keyed fingerprint also accepted), and the vault
//!   it carries is the one the write names.
//! - **Write-back: create and archive, never an edit.** `op` cannot edit an
//!   existing item safely: `op item get --format json` leaves a login's
//!   passkey out entirely (nothing shows one is there), and a JSON edit
//!   piped to `op item edit` wipes it, exiting 0 with no warning. Assigning
//!   fields on its argument list would keep it, but would put secrets on
//!   the argument list, which no adapter does. So a change to an existing
//!   item is refused (`invalid`, `op_edit_unsafe_passkeys`) before anything
//!   is run, and is made in 1Password itself. A new item (no passkey yet) is
//!   created from a template piped to `op item create -`, in a vault it
//!   names (never `op`'s default); a delete archives the whole item, which
//!   1Password can restore (`op item delete --archive`), only while
//!   upstream is still at the delete's base revision.
//!
//! Every JSON document `op` prints is held as a [`Doc`], its strings wiped
//! when it goes (copies `serde_json` makes while it parses or writes, in
//! its own buffers, are not); every refusal is a fixed code, never what
//! `op` printed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pill_proto::vault::{ItemField, SecretKind};
use serde_json::{json, Map, Value};
use zeroize::{Zeroize, Zeroizing};

use crate::cli::{CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

/// The CLI.
const OP: &str = "op";
/// The oldest `op` this adapter runs: it reads item JSON piped in.
pub const OP_MIN_VERSION: (u64, u64, u64) = (2, 23, 0);
/// Where a service account's token goes: `op`'s environment alone.
const TOKEN_ENV: &str = "OP_SERVICE_ACCOUNT_TOKEN";
/// A Connect server's settings: taken out of every run, so a stray one in
/// the inherited environment never wins over the source's own sign-in.
const CONNECT_ENV: [&str; 2] = ["OP_CONNECT_TOKEN", "OP_CONNECT_HOST"];
/// How long a probe waits on each `op` run.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// An item or vault id's most bytes (1Password's are 26 letters and digits).
const ID_MOST: usize = 64;
/// Why a change to an existing item is refused: `op` cannot see its passkey
/// and would wipe it.
pub const EDIT_UNSAFE: &str = "op_edit_unsafe_passkeys";

/// What a `jit_metadata` pull puts where a password would be: never a
/// value, only so the item is kept as a login (the hub's bounds keep only
/// items with a password or a TOTP key) while the hub seals its JIT marker
/// in its place. The value is fetched when used ([`VaultSyncAdapter::jit_fetch`]).
pub const JIT_PLACEHOLDER: &str = "pill:jit-metadata";

/// 1Password's adapter: its CLI run by `runner`.
#[derive(Clone)]
pub struct OnePasswordAdapter {
    runner: Arc<dyn CommandRunner>,
}

/// The system's runner, with its default scrubbing (`PILL_SECRET_ENV`
/// never reaches `op`).
impl Default for OnePasswordAdapter {
    fn default() -> OnePasswordAdapter {
        OnePasswordAdapter::with_runner(Arc::new(SystemCommandRunner::default()))
    }
}

impl fmt::Debug for OnePasswordAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OnePasswordAdapter").finish_non_exhaustive()
    }
}

impl OnePasswordAdapter {
    /// One whose CLI is run by `runner` (a test's script).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> OnePasswordAdapter {
        OnePasswordAdapter { runner }
    }

    /// A run that exited 0, else its failure as a fixed code.
    async fn run(&self, spec: CliSpec) -> Result<CliOutput, SyncError> {
        let out = self.runner.run(&spec).await?;
        if out.success() {
            Ok(out)
        } else {
            Err(failure(&out))
        }
    }

    /// The vault an item's own command names: the one its revision carries,
    /// else the source's `vault` setting, else (a service account, which
    /// must name one) the vault the item is listed in. None: the desktop
    /// app finds it unnamed.
    async fn vault_for(&self, auth: &Auth, settings: &BTreeMap<String, String>, id: &str, base: Option<&str>) -> Result<Option<String>, SyncError> {
        if let Some(vault) = base.and_then(vault_of_revision) {
            return Ok(Some(vault.to_owned()));
        }
        if let Some(vault) = setting(settings, "vault") {
            return Ok(Some(vault));
        }
        if matches!(auth, Auth::Desktop { .. }) {
            return Ok(None);
        }
        let listed = self.run(spec(auth, args(&["item", "list", "--categories", "Login", "--format", "json"]))).await?;
        let entries = docs(&listed.stdout)?;
        let entry = entries.iter().find(|entry| str_at(&entry.0, "id").trim() == id).ok_or(SyncError::NotFound)?;
        vault_id_of(&entry.0).map(|vault| Some(vault.to_owned())).ok_or_else(unreadable)
    }

    /// One item's full JSON, from `vault` where it is named.
    async fn get(&self, auth: &Auth, id: &str, vault: Option<&str>) -> Result<Doc, SyncError> {
        let out = self.run(spec(auth, with_vault(args(&["item", "get", id, "--format", "json"]), vault))).await?;
        let mut found = docs(&out.stdout)?;
        let doc = found.pop();
        match doc {
            Some(doc) if found.is_empty() && doc.0.is_object() => Ok(doc),
            _ => Err(unreadable()),
        }
    }

    /// A new login, created whole from a template piped in, in the vault the
    /// item or the source names (never `op`'s default). The template says its
    /// own category: `op` (2.44.0) refuses `--category` beside one.
    async fn create(&self, auth: &Auth, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let vault = req.item.vault.as_deref().map(str::trim).filter(|vault| !vault.is_empty() && !vault.chars().any(char::is_control)).map(str::to_owned).or_else(|| setting(&req.settings, "vault")).ok_or_else(|| SyncError::Invalid("vault".into()))?;
        let mut doc = Doc(json!({ "title": "", "category": "LOGIN", "fields": [], "urls": [] }));
        let every: BTreeSet<ItemField> = ItemField::ALL.into_iter().collect();
        patch(&mut doc.0, &req.item, &every);
        if str_at(&doc.0, "title").trim().is_empty() {
            put(&mut doc.0["title"], Value::String("Login".into()));
        }
        let mut create = with_vault(args(&["item", "create", "--format", "json"]), Some(&vault));
        create.push("-".into());
        let body = Zeroizing::new(serde_json::to_vec(&doc.0).map_err(|_| SyncError::Invalid("unwritable_item".into()))?);
        drop(doc);
        let out = self.run(spec(auth, create).stdin(body)).await?;
        applied(&out, &req.secrets.salt).ok_or_else(unreadable)
    }

    /// Whether `op` here is new enough: none when it cannot tell.
    async fn new_enough(&self) -> Result<Option<bool>, SyncError> {
        let out = self.run(CliSpec::new(OP, ["--version"]).env_remove(TOKEN_ENV).timeout(PROBE_TIMEOUT)).await?;
        Ok(out.stdout_str().and_then(version_of).map(|version| version >= OP_MIN_VERSION))
    }
}

#[async_trait]
impl VaultSyncAdapter for OnePasswordAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::OnePassword
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: true, supports_jit: true, supports_hub_cloud: true, supports_machine_local: true, default_locality: SyncLocality::Hub }
    }

    /// An existing item is never changed (`op` would wipe a passkey it
    /// cannot see): refused before a change is kept (VS-1R3 N5); new items
    /// and deletes still go.
    fn edits_existing(&self, _settings: &BTreeMap<String, String>) -> Result<(), SyncError> {
        Err(SyncError::Invalid(EDIT_UNSAFE.into()))
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        let probe = |state: ProbeState, detail: &str| ProviderProbe { provider: VaultProvider::OnePassword, state, detail: Some(detail.to_owned()), supports_writeback: true, node: None };
        if !ctx.on_hub && ctx.in_sandbox {
            return probe(ProbeState::Unavailable, "sandbox");
        }
        if self.runner.which(OP).is_none() {
            return probe(ProbeState::Missing, "op_cli_missing");
        }
        // Too old to read the JSON piped in: upgraded first. A version that
        // does not read is let through (the runs that follow tell).
        match self.new_enough().await {
            Ok(Some(false)) => return probe(ProbeState::Missing, "op_cli_outdated"),
            Err(SyncError::Unavailable(_)) => return probe(ProbeState::Missing, "op_cli_missing"),
            _ => {}
        }
        // On the hub each source brings its own token: `op` is all it needs.
        if ctx.on_hub {
            return probe(ProbeState::Ready, "service_account_ready");
        }
        let auth = Auth::Desktop { account: setting(&ctx.settings, "account") };
        match self.run(spec(&auth, args(&["account", "list", "--format", "json"])).timeout(PROBE_TIMEOUT)).await {
            Ok(out) => match docs(&out.stdout) {
                Ok(accounts) if !accounts.is_empty() => probe(ProbeState::Ready, "signed_in"),
                Ok(_) => probe(ProbeState::NeedsPermission, "no_accounts"),
                Err(_) => probe(ProbeState::Locked, "unreadable_output"),
            },
            Err(SyncError::Unavailable(_)) => probe(ProbeState::Missing, "op_cli_missing"),
            Err(SyncError::NeedsPermission) => probe(ProbeState::NeedsPermission, "app_integration_off"),
            Err(SyncError::TimedOut) => probe(ProbeState::Locked, "timed_out"),
            Err(_) => probe(ProbeState::Locked, "locked"),
        }
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let auth = auth_of(&req.secrets, &req.settings)?;
        let salt: &[u8] = &req.secrets.salt;
        let mut list = args(&["item", "list", "--categories", "Login", "--format", "json"]);
        if let Some(vault) = vault_filter(&req.scope, &req.settings) {
            list.push(format!("--vault={vault}"));
        }
        let listed = self.run(spec(&auth, list)).await?;
        let (entries, list_cut) = docs_bounded(&listed)?;
        // Only the entries in scope go on: no item out of scope is read.
        let in_scope: Vec<&Doc> = entries.iter().filter(|entry| base_of(&entry.0).is_some_and(|item| scope_takes(&req.scope, &item))).collect();
        let wanted: BTreeSet<String> = in_scope.iter().map(|entry| str_at(&entry.0, "id").trim().to_owned()).collect();
        let (mut items, complete, cut) = match req.mode {
            SyncMode::JitMetadata => (in_scope.iter().filter_map(|entry| listed_item_of(&entry.0, salt)).collect::<Vec<_>>(), true, false),
            SyncMode::Mirror if wanted.is_empty() => (Vec::new(), true, false),
            SyncMode::Mirror => {
                // Every wanted item's details in one run: their entries piped in.
                let piped = Doc(Value::Array(in_scope.iter().map(|entry| entry.0.clone()).collect()));
                let body = Zeroizing::new(serde_json::to_vec(&piped.0).map_err(|_| unreadable())?);
                drop(piped);
                let got = self.run(spec(&auth, args(&["item", "get", "-", "--format", "json"])).stdin(body)).await?;
                let (details, cut) = docs_bounded(&got)?;
                let items: Vec<ExternalItem> = details.iter().filter_map(|doc| item_of(&doc.0, salt)).collect();
                let seen: BTreeSet<&str> = items.iter().map(|item| item.external_id.as_str()).collect();
                let complete = wanted.iter().all(|id| seen.contains(id.as_str()));
                (items, complete, cut)
            }
        };
        items.retain(|item| scope_takes(&req.scope, item));
        let truncated = list_cut || cut;
        Ok(PullBatch { items, complete: complete && !truncated, truncated, supports_writeback: None, vaults_listed: None, vaults_open: None })
    }

    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let auth = auth_of(&req.secrets, &req.settings)?;
        let salt: &[u8] = &req.secrets.salt;
        let id = req.item.external_id.trim();
        if id.is_empty() {
            if req.op == WritebackOp::Delete {
                return Err(SyncError::Invalid("external_id".into()));
            }
            return self.create(&auth, req).await;
        }
        let id = checked_id(id)?;
        if req.op == WritebackOp::Upsert {
            // An edit would wipe a passkey `op` cannot show: never made.
            return Err(SyncError::Invalid(EDIT_UNSAFE.into()));
        }
        let gone = || PushOutcome::Applied { external_id: id.to_owned(), new_hash: String::new(), updated_at: None };
        let vault = match self.vault_for(&auth, &req.settings, id, req.base_revision.as_deref()).await {
            Ok(vault) => vault,
            // Listed nowhere: what a delete wanted.
            Err(SyncError::NotFound) => return Ok(gone()),
            Err(err) => return Err(err),
        };
        let current = match self.get(&auth, id, vault.as_deref()).await {
            Ok(doc) => doc,
            // Gone already (`op` says it is no item, nothing broader).
            Err(SyncError::NotFound) => return Ok(gone()),
            Err(err) => return Err(err),
        };
        let upstream = item_of(&current.0, salt).ok_or_else(unreadable)?;
        drop(current);
        if !base_matches(req.base_revision.as_deref(), &upstream, salt) {
            return Ok(PushOutcome::Conflict { upstream });
        }
        drop(upstream);
        self.run(spec(&auth, with_vault(args(&["item", "delete", id, "--archive"]), vault.as_deref()))).await?;
        Ok(gone())
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let auth = auth_of(&req.secrets, &req.settings)?;
        let id = checked_id(&req.external_id)?;
        // The vault its last pull named: no list of every vault (VS-1R3 X3).
        // An item moved since is not found there until the next pull notes
        // its new vault in its provenance (refreshed on every pull).
        let vault = match req.vault.as_deref().map(str::trim).filter(|vault| !vault.is_empty() && !vault.chars().any(char::is_control)) {
            Some(vault) => Some(vault.to_owned()),
            None => self.vault_for(&auth, &req.settings, id, None).await?,
        };
        let doc = self.get(&auth, id, vault.as_deref()).await?;
        item_of(&doc.0, &req.secrets.salt).map(Zeroizing::new).ok_or_else(unreadable)
    }
}

// ------------------------------------------------------------ signing in

/// How a run signs in.
enum Auth {
    /// The source's service account token, in `op`'s environment.
    ServiceAccount(Zeroizing<String>),
    /// The person's own signed-in `op` (the desktop app's integration).
    Desktop { account: Option<String> },
}

/// A credential given as JSON.
#[derive(Default, serde::Deserialize)]
struct Credential {
    #[serde(default)]
    service_account_token: String,
    #[serde(default)]
    token: String,
}

impl Drop for Credential {
    fn drop(&mut self) {
        self.service_account_token.zeroize();
        self.token.zeroize();
    }
}

/// A service account token from a source's credential: the token itself,
/// or a JSON object carrying it. None when it is no token (empty, spaces or
/// control characters in it).
fn token_of(credential: &str) -> Option<Zeroizing<String>> {
    let text = credential.trim();
    let token = if text.starts_with('{') {
        let mut parsed: Credential = serde_json::from_str(text).ok()?;
        Zeroizing::new(if parsed.service_account_token.trim().is_empty() { std::mem::take(&mut parsed.token) } else { std::mem::take(&mut parsed.service_account_token) })
    } else {
        Zeroizing::new(text.to_owned())
    };
    let token = token.trim();
    (!token.is_empty() && !token.chars().any(|c| c.is_control() || c.is_whitespace())).then(|| Zeroizing::new(token.to_owned()))
}

/// A non-secret setting, trimmed; none when empty or not one line.
fn setting(settings: &BTreeMap<String, String>, key: &str) -> Option<String> {
    settings.get(key).map(|value| value.trim()).filter(|value| !value.is_empty() && !value.chars().any(char::is_control)).map(str::to_owned)
}

/// How a source's runs sign in: its `mode`, else a service account where it
/// has a credential and the desktop app where it has none. A credential
/// that is there but is no token (blank, unreadable JSON, no token in it)
/// is refused, never taken as none: it never falls back to whoever is
/// signed in to `op` on that machine.
fn auth_of(secrets: &SourceSecrets, settings: &BTreeMap<String, String>) -> Result<Auth, SyncError> {
    let given = secrets.credential.is_some();
    let token = secrets.credential.as_deref().map(String::as_str).and_then(token_of);
    let account = setting(settings, "account");
    match setting(settings, "mode").map(|mode| mode.to_ascii_lowercase()).as_deref() {
        Some("desktop") => Ok(Auth::Desktop { account }),
        Some("service_account") => token.map(Auth::ServiceAccount).ok_or(SyncError::BadCredential),
        None => match (token, given) {
            (Some(token), _) => Ok(Auth::ServiceAccount(token)),
            (None, true) => Err(SyncError::BadCredential),
            (None, false) => Ok(Auth::Desktop { account }),
        },
        Some(_) => Err(SyncError::Invalid("mode".into())),
    }
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

/// One run of `op` with `args`, signed in as `auth` says: the token in its
/// environment (never its arguments), or the desktop app's sign-in with no
/// stray token or Connect server in the way.
fn spec(auth: &Auth, mut args: Vec<String>) -> CliSpec {
    let mut spec = match auth {
        Auth::ServiceAccount(token) => CliSpec::new(OP, args).env(TOKEN_ENV, token.clone()),
        Auth::Desktop { account } => {
            if let Some(account) = account {
                args.push(format!("--account={account}"));
            }
            CliSpec::new(OP, args).env_remove(TOKEN_ENV)
        }
    };
    for key in CONNECT_ENV {
        spec = spec.env_remove(key);
    }
    spec
}

/// `args` with `--vault=<vault>` where one is named. (`op item create` reads
/// its JSON piped in alone: never with `--template`, which `op` refuses
/// beside piped input.)
fn with_vault(mut args: Vec<String>, vault: Option<&str>) -> Vec<String> {
    if let Some(vault) = vault {
        args.push(format!("--vault={vault}"));
    }
    args
}

/// The vault a pull lists alone: the scope's one vault, else the source's
/// `vault` setting where the scope names none.
fn vault_filter(scope: &VaultSourceScope, settings: &BTreeMap<String, String>) -> Option<String> {
    match scope.vaults.as_slice() {
        [one] => Some(one.trim().to_owned()).filter(|vault| !vault.is_empty() && !vault.chars().any(char::is_control)),
        [] => setting(settings, "vault"),
        _ => None,
    }
}

/// Whether `id` reads as 1Password's own: letters and digits alone, so it
/// is never taken for a flag on `op`'s argument list.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_MOST && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn checked_id(id: &str) -> Result<&str, SyncError> {
    let id = id.trim();
    if id_ok(id) {
        Ok(id)
    } else {
        Err(SyncError::Invalid("external_id".into()))
    }
}

fn unreadable() -> SyncError {
    SyncError::Provider("unreadable_output".into())
}

/// A failed run as a fixed code, read from what `op` said on standard
/// error (never carried on).
fn failure(out: &CliOutput) -> SyncError {
    let said = Zeroizing::new(String::from_utf8_lossy(&out.stderr).to_ascii_lowercase());
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if has(&["too many requests", "rate limit", "(429)"]) {
        return SyncError::Provider("rate_limited".into());
    }
    // Before a `(403)` is read as a permission: `op` answers a revoked token
    // `(403) Forbidden (Service Account Deleted)`, and one cut short or
    // mistyped `failed to DecodeSACredentials`.
    if has(&["unauthorized", "(401)", "invalid token", "token is invalid", "invalid service account token", "authentication failed", "failed to authenticate", "invalid bearer", "service account deleted", "user deleted", "failed to decodesacredentials"]) {
        return SyncError::BadCredential;
    }
    if has(&["not currently signed in", "not signed in", "session expired", "authorization prompt dismissed", "authorization timeout", "no accounts configured", "locked", "sign in"]) {
        return SyncError::Locked;
    }
    if has(&["app integration", "connecting to desktop app", "connect to the 1password app", "1password app is not running", "does not have permission", "permission denied", "forbidden", "(403)"]) {
        return SyncError::NeedsPermission;
    }
    // Only `op`'s own word that the item is none is taken as gone; a vault
    // or account it could not find is no deleted item.
    if has(&["isn't an item"]) {
        return SyncError::NotFound;
    }
    if has(&["not found", "could not find", "doesn't exist", "does not exist"]) {
        return SyncError::Provider("op_not_found".into());
    }
    SyncError::Provider("op_failed".into())
}

// ------------------------------------------------------------ reading JSON

/// A JSON document `op` printed: every string in it wiped when it goes.
struct Doc(Value);

impl Drop for Doc {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// Every string in `value` zeroed.
fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

/// What `op` printed: one array, one object, or a stream of objects (as
/// `op item get -` prints one per item), each a [`Doc`].
fn docs(bytes: &[u8]) -> Result<Vec<Doc>, SyncError> {
    let mut out = Vec::new();
    for value in serde_json::Deserializer::from_slice(bytes).into_iter::<Value>() {
        match value.map_err(|_| unreadable())? {
            Value::Array(list) => out.extend(list.into_iter().map(Doc)),
            other => out.push(Doc(other)),
        }
    }
    Ok(out)
}

/// As [`docs`], for output that may have been cut at its bound: what read
/// whole before the cut, and whether it was cut. Output that was not cut
/// and does not read is refused.
fn docs_bounded(out: &CliOutput) -> Result<(Vec<Doc>, bool), SyncError> {
    if !out.truncated {
        return Ok((docs(&out.stdout)?, false));
    }
    let mut kept = Vec::new();
    for value in serde_json::Deserializer::from_slice(&out.stdout).into_iter::<Value>() {
        match value {
            Ok(Value::Array(list)) => kept.extend(list.into_iter().map(Doc)),
            Ok(other) => kept.push(Doc(other)),
            Err(_) => break,
        }
    }
    Ok((kept, true))
}

fn str_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// An item's urls, its primary first, each once.
fn urls_of(doc: &Value) -> Vec<String> {
    let mut found: Vec<(bool, &str)> = doc.get("urls").and_then(Value::as_array).into_iter().flatten().map(|url| (url.get("primary").and_then(Value::as_bool) == Some(true), str_at(url, "href").trim())).filter(|(_, href)| !href.is_empty()).collect();
    found.sort_by_key(|(primary, _)| !*primary);
    let mut urls: Vec<String> = Vec::new();
    for (_, href) in found {
        if !urls.iter().any(|url| url == href) {
            urls.push(href.to_owned());
        }
    }
    urls
}

/// What every item carries, listed or in full: id, title, vault, urls and
/// when it last changed. None for an id that is not 1Password's.
fn base_of(doc: &Value) -> Option<ExternalItem> {
    let id = str_at(doc, "id").trim();
    if !id_ok(id) {
        return None;
    }
    let mut item = ExternalItem::new(id, str_at(doc, "title").trim());
    item.kind = SecretKind::Password;
    item.vault = doc.get("vault").map(|vault| str_at(vault, "name").trim()).filter(|name| !name.is_empty()).map(str::to_owned);
    item.urls = urls_of(doc);
    item.external_updated_at = rfc3339_millis(str_at(doc, "updated_at"));
    Some(item)
}

/// The id of an item's vault, where it reads as 1Password's own.
fn vault_id_of(doc: &Value) -> Option<&str> {
    doc.get("vault").map(|vault| str_at(vault, "id").trim()).filter(|id| id_ok(id))
}

/// An item's revision: its 1Password version and its vault's id
/// (`op:v7@<vault id>`), else its keyed fingerprint.
fn revision_of(doc: &Value, salt: &[u8], item: &ExternalItem) -> String {
    match (doc.get("version").and_then(Value::as_u64), vault_id_of(doc)) {
        (Some(version), Some(vault)) => format!("op:v{version}@{vault}"),
        (Some(version), None) => format!("op:v{version}"),
        (None, _) => item_hash(salt, item),
    }
}

/// The vault id a revision carries (`op:v7@<vault id>`), where it reads as
/// 1Password's own.
fn vault_of_revision(revision: &str) -> Option<&str> {
    let (_, vault) = revision.trim().strip_prefix("op:v")?.split_once('@')?;
    id_ok(vault).then_some(vault)
}

/// A revision's version alone (`op:v7`), its vault left off.
fn version_of_revision(revision: &str) -> Option<&str> {
    let revision = revision.trim();
    let version = revision.split_once('@').map_or(revision, |(version, _)| version);
    version.strip_prefix("op:v").filter(|digits| !digits.is_empty() && digits.bytes().all(|d| d.is_ascii_digit())).map(|_| version)
}

/// `op --version`'s answer (`2.30.3`, `v2.24.0-beta.01`) as numbers.
fn version_of(text: &str) -> Option<(u64, u64, u64)> {
    let word = text.split_whitespace().next()?;
    let word = word.strip_prefix('v').unwrap_or(word);
    let mut parts = word.split(['.', '-', '+']).map(|part| part.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next().flatten().unwrap_or(0);
    let patch = parts.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// A full item (`op item get`): its username, password, notes and TOTP key
/// read by their purpose and type.
fn item_of(doc: &Value, salt: &[u8]) -> Option<ExternalItem> {
    let mut item = base_of(doc)?;
    let title = str_at(doc, "title");
    for field in doc.get("fields").and_then(Value::as_array).into_iter().flatten() {
        let value = str_at(field, "value");
        match (str_at(field, "purpose"), str_at(field, "type")) {
            ("USERNAME", _) if item.username.is_empty() => item.username = value.to_owned(),
            ("PASSWORD", _) if item.password.is_empty() => item.password = value.to_owned(),
            ("NOTES", _) if item.notes.is_none() && !value.is_empty() => item.notes = Some(value.to_owned()),
            (_, "OTP") if item.totp_uri.is_none() => item.totp_uri = otp_uri(value, title),
            _ => {}
        }
    }
    item.external_hash = revision_of(doc, salt, &item);
    Some(item)
}

/// A listed item (`op item list`), for `jit_metadata`: no secret read, its
/// username from what the list adds, [`JIT_PLACEHOLDER`] for its password.
fn listed_item_of(doc: &Value, salt: &[u8]) -> Option<ExternalItem> {
    let mut item = base_of(doc)?;
    item.username = str_at(doc, "additional_information").trim().to_owned();
    item.password = JIT_PLACEHOLDER.to_owned();
    item.external_hash = revision_of(doc, salt, &item);
    Some(item)
}

/// A TOTP field's value as an `otpauth://` URI: as it is when it is one,
/// else a base32 key made one (labelled with the item's title). None when
/// it is neither.
fn otp_uri(value: &str, title: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.get(..10).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://")) {
        return Some(value.to_owned());
    }
    let key = Zeroizing::new(value.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect::<String>());
    if key.is_empty() || !key.chars().all(|c| matches!(c, 'A'..='Z' | '2'..='7' | '=')) {
        return None;
    }
    let title = title.trim();
    let label = percent_encode(if title.is_empty() { "1Password" } else { title });
    Some(format!("otpauth://totp/{label}?secret={}", key.trim_end_matches('=')))
}

/// Every byte but RFC 3986's unreserved ones as `%XX`.
fn percent_encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// An RFC 3339 time (`2023-11-14T22:13:20.123Z`, `...+04:00`) in Unix
/// milliseconds.
fn rfc3339_millis(text: &str) -> Option<pill_proto::Millis> {
    let text = text.trim();
    let b = text.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { text.get(from..to).filter(|digits| digits.bytes().all(|d| d.is_ascii_digit()))?.parse().ok() };
    let (year, month, day, hour, minute, second) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = text.get(19..)?;
    let mut millis = 0i64;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let first3: String = fraction[..digits].chars().chain("000".chars()).take(3).collect();
        millis = first3.parse().ok()?;
        rest = &fraction[digits..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first() {
                Some(b'+') => 1,
                Some(b'-') => -1,
                _ => return None,
            };
            let zone = rest.get(1..)?;
            if zone.len() != 5 || zone.as_bytes()[2] != b':' {
                return None;
            }
            let (hours, minutes): (i64, i64) = (zone.get(..2)?.parse().ok()?, zone.get(3..)?.parse().ok()?);
            sign * (hours * 3600 + minutes * 60)
        }
    };
    let days = days_from_civil(year, month, day);
    Some((days * 86_400 + hour * 3600 + minute * 60 + second - offset) * 1000 + millis)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Whether upstream is still at the revision a write was based on.
fn base_matches(base: Option<&str>, upstream: &ExternalItem, salt: &[u8]) -> bool {
    base.map(str::trim).is_some_and(|base| {
        let same_version = version_of_revision(base).is_some_and(|version| version_of_revision(&upstream.external_hash) == Some(version));
        !base.is_empty() && (base == upstream.external_hash || same_version || base == item_hash(salt, upstream))
    })
}

/// A write's outcome, read from the item `op` printed back.
fn applied(out: &CliOutput, salt: &[u8]) -> Option<PushOutcome> {
    let item = docs(&out.stdout).ok().and_then(|mut found| found.pop()).and_then(|doc| item_of(&doc.0, salt))?;
    Some(PushOutcome::Applied { external_id: item.external_id.clone(), new_hash: item.external_hash.clone(), updated_at: item.external_updated_at })
}

// ------------------------------------------------------------ writing JSON

/// `slot` replaced by `new`, its old strings wiped first.
fn put(slot: &mut Value, new: Value) {
    wipe(slot);
    *slot = new;
}

/// The item's `fields`, made a list where it is none.
fn fields_mut(obj: &mut Map<String, Value>) -> &mut Vec<Value> {
    let slot = obj.entry("fields").or_insert_with(|| Value::Array(Vec::new()));
    if !slot.is_array() {
        put(slot, Value::Array(Vec::new()));
    }
    slot.as_array_mut().expect("a list, made one above")
}

/// The changed fields of `item` written into an item's own JSON, every
/// other part of it (custom fields, sections, tags, urls Pill
/// could not read) kept as it is. Used to build a new item's template
/// alone: an existing item is never edited (see the module's notes).
fn patch(doc: &mut Value, item: &ExternalItem, changed: &BTreeSet<ItemField>) {
    let Some(obj) = doc.as_object_mut() else { return };
    for field in changed {
        match field {
            ItemField::Label => {
                let label = item.label.trim();
                if !label.is_empty() {
                    put(obj.entry("title").or_insert(Value::Null), Value::String(label.to_owned()));
                }
            }
            ItemField::Username => set_purpose(obj, "USERNAME", "username", "STRING", &item.username),
            ItemField::Password => set_purpose(obj, "PASSWORD", "password", "CONCEALED", &item.password),
            ItemField::Notes => set_purpose(obj, "NOTES", "notesPlain", "STRING", item.notes.as_deref().unwrap_or_default()),
            ItemField::TotpUri => set_otp(obj, item.totp_uri.as_deref()),
            ItemField::Urls => set_urls(obj, &item.urls),
            ItemField::Unknown => {}
        }
    }
}

/// The field with `purpose` set to `value` (added where there is none and
/// `value` is not empty).
fn set_purpose(obj: &mut Map<String, Value>, purpose: &str, id: &str, kind: &str, value: &str) {
    let fields = fields_mut(obj);
    if let Some(field) = fields.iter_mut().find(|field| str_at(field, "purpose") == purpose) {
        if let Some(field) = field.as_object_mut() {
            put(field.entry("value").or_insert(Value::Null), Value::String(value.to_owned()));
        }
        return;
    }
    if !value.is_empty() {
        fields.push(json!({ "id": id, "type": kind, "purpose": purpose, "label": id, "value": value }));
    }
}

/// The first TOTP field set to `uri`, added where there is none, taken out
/// when `uri` is none.
fn set_otp(obj: &mut Map<String, Value>, uri: Option<&str>) {
    let uri = uri.map(str::trim).filter(|uri| !uri.is_empty());
    let fields = fields_mut(obj);
    let at = fields.iter().position(|field| str_at(field, "type") == "OTP");
    match (at, uri) {
        (Some(at), Some(uri)) => {
            if let Some(field) = fields[at].as_object_mut() {
                put(field.entry("value").or_insert(Value::Null), Value::String(uri.to_owned()));
                // The current code, read with the old key: never sent back.
                if let Some(mut code) = field.remove("totp") {
                    wipe(&mut code);
                }
            }
        }
        (Some(at), None) => {
            let mut gone = fields.remove(at);
            wipe(&mut gone);
        }
        (None, Some(uri)) => fields.push(json!({ "type": "OTP", "label": "one-time password", "value": uri })),
        (None, None) => {}
    }
}

/// The item's urls made `urls` (the first primary), each kept url's own
/// label kept, and every url upstream Pill could not read (an app link)
/// kept beside them.
///
/// Only ever on a new item's template, which has none. It would drop those of
/// an existing item past the first [`crate::URLS_MOST`] a pull carries: were
/// one ever edited, it would have to go by what Pill had
/// ([`PushRequest::urls_given`]), as Bitwarden's and KeePassXC's do.
fn set_urls(obj: &mut Map<String, Value>, urls: &[String]) {
    let old: Vec<Value> = match obj.remove("urls") {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    };
    let mut out: Vec<Value> = Vec::new();
    let mut hrefs: Vec<String> = Vec::new();
    for href in urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty()) {
        if hrefs.iter().any(|seen| seen == href) {
            continue;
        }
        let mut entry = old.iter().find(|url| str_at(url, "href").trim() == href).cloned().unwrap_or_else(|| json!({ "href": href }));
        if let Some(entry) = entry.as_object_mut() {
            entry.insert("primary".into(), Value::Bool(out.is_empty()));
        }
        hrefs.push(href.to_owned());
        out.push(entry);
    }
    for url in &old {
        let href = str_at(url, "href").trim();
        if !href.is_empty() && crate::normalize_url(href).is_none() && !hrefs.iter().any(|seen| seen == href) {
            let mut kept = url.clone();
            if let Some(kept) = kept.as_object_mut() {
                kept.insert("primary".into(), Value::Bool(out.is_empty()));
            }
            hrefs.push(href.to_owned());
            out.push(kept);
        }
    }
    obj.insert("urls".into(), Value::Array(out));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{CliError, MockCommandRunner};

    const TOKEN: &str = "ops_eyJzaWduSW5BZGRyZXNzIjoibXkuMXBhc3N3b3JkLmNvbSJ9xyz";
    const PASSWORD: &str = "hunter2-correct-horse";
    const NEW_PASSWORD: &str = "Tr0ub4dor-and-3";
    const SALT: &[u8] = b"salt";

    fn mock() -> Arc<MockCommandRunner> {
        Arc::new(MockCommandRunner::new().installed("op"))
    }

    fn adapter(mock: &Arc<MockCommandRunner>) -> OnePasswordAdapter {
        OnePasswordAdapter::with_runner(mock.clone())
    }

    fn secrets(token: Option<&str>) -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: token.map(|token| Zeroizing::new(token.to_owned())) }
    }

    fn failed(stderr: &str) -> Result<CliOutput, CliError> {
        Ok(CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false })
    }

    fn bytes(value: &Value) -> Vec<u8> {
        serde_json::to_vec(value).unwrap()
    }

    /// Objects one after another, as `op item get -` prints them.
    fn stream(values: &[Value]) -> Vec<u8> {
        values.iter().flat_map(|value| [bytes(value), b"\n".to_vec()].concat()).collect()
    }

    fn listed(id: &str, title: &str, vault: &str, version: u64) -> Value {
        json!({
            "id": id, "title": title, "version": version, "category": "LOGIN",
            "vault": { "id": "vlt1", "name": vault },
            "additional_information": "alice@example.com",
            "updated_at": "2023-11-14T22:13:20Z",
            "urls": [{ "primary": true, "href": "https://github.com/login" }]
        })
    }

    fn full(id: &str, title: &str, vault: &str, version: u64, password: &str) -> Value {
        json!({
            "id": id, "title": title, "version": version, "category": "LOGIN",
            "vault": { "id": "vlt1", "name": vault },
            "updated_at": "2023-11-14T22:13:20.123Z",
            "tags": ["work"],
            "sections": [{ "id": "s1", "label": "Extra" }],
            "fields": [
                { "id": "username", "type": "STRING", "purpose": "USERNAME", "label": "username", "value": "alice@example.com" },
                { "id": "password", "type": "CONCEALED", "purpose": "PASSWORD", "label": "password", "value": password, "password_details": { "strength": "FANTASTIC" } },
                { "id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain", "value": "recovery codes in the safe" },
                { "id": "otp1", "type": "OTP", "label": "one-time password", "value": "otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP", "totp": "123456" },
                { "id": "pin1", "type": "STRING", "label": "pin", "value": "4242-custom", "section": { "id": "s1" } }
            ],
            "urls": [
                { "href": "android://com.github.app", "label": "app" },
                { "primary": true, "href": "https://github.com/login" }
            ]
        })
    }

    fn push_req(op: WritebackOp, item: ExternalItem, base: Option<&str>, changed: &[ItemField]) -> PushRequest {
        PushRequest { source_id: "vs_1p".into(), op, item, base_revision: base.map(str::to_owned), changed: changed.iter().copied().collect(), urls_given: None, secrets: secrets(Some(TOKEN)), settings: BTreeMap::new() }
    }

    /// No secret on any argument list; the token never on standard input;
    /// never `--template` (refused by `op` beside piped input); never an
    /// edit; and every service account run on one item naming its vault.
    fn assert_safe_runs(mock: &MockCommandRunner) {
        mock.assert_never_in_args(TOKEN);
        mock.assert_never_in_args(PASSWORD);
        mock.assert_never_in_args(NEW_PASSWORD);
        assert!(!mock.any_input_contains(TOKEN.as_bytes()), "the token never goes on standard input");
        for run in mock.runs() {
            assert!(!run.args.iter().any(|arg| arg.starts_with("--template")), "never --template: {:?}", run.args);
            let one_item = run.args.len() > 2 && run.args[0] == "item" && ["get", "edit", "delete", "create"].contains(&run.args[1].as_str()) && run.args[2] != "-";
            if one_item && run.env_keys.contains(&TOKEN_ENV.to_owned()) {
                assert!(run.args.iter().any(|arg| arg.starts_with("--vault=")), "a service account names the vault: {:?}", run.args);
            }
            assert_ne!(run.args.get(1).map(String::as_str), Some("edit"), "an existing item is never edited");
            if run.args.get(1).map(String::as_str) == Some("create") {
                assert!(run.stdin_bytes.is_some(), "its JSON piped in");
            }
        }
    }

    #[test]
    fn its_default_keeps_the_system_runner_and_its_capabilities() {
        let adapter = OnePasswordAdapter::default();
        assert_eq!(adapter.provider(), VaultProvider::OnePassword);
        let caps = adapter.capabilities();
        assert!(caps.supports_writeback && caps.supports_jit && caps.supports_hub_cloud && caps.supports_machine_local);
        assert_eq!(caps.default_locality, SyncLocality::Hub);
        assert!(!format!("{adapter:?}").is_empty());
    }

    #[tokio::test]
    async fn probe_on_the_hub_in_a_sandbox_and_with_no_cli() {
        let ready = mock();
        ready.push_ok(b"2.30.3\n".to_vec());
        let probed = adapter(&ready).probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Ready, Some("service_account_ready")));
        assert!(probed.supports_writeback);
        let runs = ready.runs();
        assert_eq!(runs.len(), 1, "the hub needs only the CLI");
        assert_eq!(runs[0].args, args(&["--version"]));
        let missing = Arc::new(MockCommandRunner::new());
        let probed = adapter(&missing).probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Missing, Some("op_cli_missing")));
        let probed = adapter(&missing).probe(&ProbeContext::here(false, false)).await;
        assert_eq!(probed.state, ProbeState::Missing);
        let probed = adapter(&ready).probe(&ProbeContext::here(false, true)).await;
        assert_eq!(probed.state, ProbeState::Unavailable);
        assert_eq!(ready.runs().len(), 1, "nothing run in a sandbox");
    }

    #[tokio::test]
    async fn probe_refuses_an_op_too_old_for_json_piped_in() {
        let old = mock();
        old.push_ok(b"2.22.1\n".to_vec());
        let probed = adapter(&old).probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Missing, Some("op_cli_outdated")));
        assert_eq!(version_of("2.23.0"), Some((2, 23, 0)));
        assert_eq!(version_of("v2.24.0-beta.01\n"), Some((2, 24, 0)));
        assert_eq!(version_of("10"), Some((10, 0, 0)));
        assert_eq!(version_of("unknown"), None);
        assert!(version_of("2.23.0").unwrap() >= OP_MIN_VERSION && version_of("2.22.9").unwrap() < OP_MIN_VERSION);
        // A version that does not read is let through.
        let odd = mock();
        odd.push_ok(b"dev build\n".to_vec());
        assert_eq!(adapter(&odd).probe(&ProbeContext::here(true, false)).await.state, ProbeState::Ready);
    }

    #[tokio::test]
    async fn probe_on_a_machine_reads_its_accounts() {
        let mock = mock();
        let version = || mock.push_ok(b"2.30.3\n".to_vec());
        version();
        mock.push_ok(bytes(&json!([{ "url": "my.1password.com", "email": "a@example.com", "user_uuid": "U1", "account_uuid": "A1" }])));
        version();
        mock.push_ok(b"[]".to_vec());
        version();
        mock.push(failed("[ERROR] 2026/12/22 11:00:00 You are not currently signed in. Please run `op signin --help` for instructions"));
        version();
        mock.push(failed("[ERROR] cannot connect to the 1Password app: app integration is turned off"));
        version();
        mock.push(Err(CliError::TimedOut));
        let mut ctx = ProbeContext::here(false, false);
        ctx.settings.insert("account".into(), "my".into());
        let one = adapter(&mock);
        let mut states: Vec<(ProbeState, Option<String>)> = Vec::new();
        for _ in 0..5 {
            let probed = one.probe(&ctx).await;
            states.push((probed.state, probed.detail));
        }
        assert_eq!(states[0], (ProbeState::Ready, Some("signed_in".into())));
        assert_eq!(states[1], (ProbeState::NeedsPermission, Some("no_accounts".into())));
        assert_eq!(states[2].0, ProbeState::Locked);
        assert_eq!(states[3], (ProbeState::NeedsPermission, Some("app_integration_off".into())));
        assert_eq!(states[4], (ProbeState::Locked, Some("timed_out".into())));
        let runs = mock.runs();
        assert_eq!(runs[1].args, args(&["account", "list", "--format", "json", "--account=my"]));
        assert!(runs.iter().all(|run| run.env_keys.is_empty()), "the desktop app signs in, no token");
    }

    #[tokio::test]
    async fn a_mirror_pull_reads_only_items_in_scope_in_one_batched_run() {
        let mock = mock();
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7), listed("item2", "Bank", "Personal", 2)])));
        mock.push_ok(stream(&[full("item1", "GitHub", "Work", 7, PASSWORD)]));
        let req = PullRequest { source_id: "vs_1p".into(), scope: VaultSourceScope { vaults: vec!["work".into(), "Shared".into()], ..Default::default() }, mode: SyncMode::Mirror, secrets: secrets(Some(TOKEN)), ..Default::default() };
        let batch = adapter(&mock).pull(&req).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.items.len(), 1, "only the scope's vaults");
        let item = &batch.items[0];
        assert_eq!((item.external_id.as_str(), item.label.as_str(), item.vault.as_deref()), ("item1", "GitHub", Some("Work")));
        assert_eq!((item.username.as_str(), item.password.as_str()), ("alice@example.com", PASSWORD));
        assert_eq!(item.notes.as_deref(), Some("recovery codes in the safe"));
        assert_eq!(item.totp_uri.as_deref(), Some("otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(item.urls, vec!["https://github.com/login".to_owned(), "android://com.github.app".to_owned()], "the primary first");
        assert_eq!(item.external_updated_at, Some(1_700_000_000_123));
        assert_eq!(item.external_hash, "op:v7@vlt1");
        assert_eq!(item.kind, SecretKind::Password);
        let runs = mock.runs();
        assert_eq!(runs.len(), 2, "never one run per item");
        assert_eq!(runs[0].args, args(&["item", "list", "--categories", "Login", "--format", "json"]), "two vaults: none named to op");
        assert_eq!(runs[1].args, args(&["item", "get", "-", "--format", "json"]));
        assert!(runs[1].stdin_bytes.is_some_and(|n| n > 0), "the entries piped in");
        assert!(mock.any_input_contains(b"\"item1\""));
        assert!(!mock.any_input_contains(b"\"item2\""), "an item out of scope is never read");
        assert!(runs.iter().all(|run| run.env_keys == vec![TOKEN_ENV.to_owned()]));
        assert_safe_runs(&mock);
        // Kept whole through the registry's bounds.
        assert_eq!(bounded(batch).items.len(), 1);
        // A domain scope filters before the read too; none left: no read.
        let none = self::mock();
        none.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7)])));
        let req = PullRequest { scope: VaultSourceScope { allow_domains: vec!["gitlab.com".into()], ..Default::default() }, secrets: secrets(Some(TOKEN)), ..Default::default() };
        let batch = adapter(&none).pull(&req).await.unwrap();
        assert!(batch.items.is_empty() && batch.complete && none.runs().len() == 1);
    }

    #[tokio::test]
    async fn a_pull_names_one_vault_and_is_incomplete_when_details_go_missing() {
        let mock = mock();
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7), listed("item3", "Gone", "Work", 1)])));
        mock.push_ok(stream(&[full("item1", "GitHub", "Work", 7, PASSWORD)]));
        let req = PullRequest { scope: VaultSourceScope { vaults: vec!["Work".into()], ..Default::default() }, secrets: secrets(Some(TOKEN)), ..Default::default() };
        let batch = adapter(&mock).pull(&req).await.unwrap();
        assert_eq!(batch.items.len(), 1);
        assert!(!batch.complete, "a listed item with no details is never taken as deleted");
        assert!(mock.runs()[0].args.contains(&"--vault=Work".to_owned()));
        // None listed: no second run, and complete.
        let empty = self::mock();
        empty.push_ok(b"[]".to_vec());
        let batch = adapter(&empty).pull(&PullRequest { secrets: secrets(Some(TOKEN)), ..Default::default() }).await.unwrap();
        assert!(batch.items.is_empty() && batch.complete && empty.runs().len() == 1);
        assert_safe_runs(&mock);
    }

    #[tokio::test]
    async fn output_cut_at_its_bound_keeps_what_read_and_is_never_complete() {
        let mock = mock();
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7), listed("item2", "Bank", "Work", 2)])));
        let mut cut = stream(&[full("item1", "GitHub", "Work", 7, PASSWORD)]);
        cut.extend_from_slice(br#"{"id":"item2","title":"Ba"#);
        mock.push(Ok(CliOutput { status: 0, stdout: Zeroizing::new(cut), stderr: Zeroizing::new(Vec::new()), truncated: true }));
        let batch = adapter(&mock).pull(&PullRequest { secrets: secrets(Some(TOKEN)), ..Default::default() }).await.unwrap();
        assert_eq!(batch.items.len(), 1);
        assert!(batch.truncated && !batch.complete);
        // Cut and unreadable whole: nothing, still never complete.
        let list_cut = self::mock();
        list_cut.push(Ok(CliOutput { status: 0, stdout: Zeroizing::new(br#"[{"id":"item1","tit"#.to_vec()), stderr: Zeroizing::new(Vec::new()), truncated: true }));
        let batch = adapter(&list_cut).pull(&PullRequest { secrets: secrets(Some(TOKEN)), ..Default::default() }).await.unwrap();
        assert!(batch.items.is_empty() && batch.truncated && !batch.complete);
        assert_safe_runs(&mock);
    }

    #[tokio::test]
    async fn a_jit_pull_reads_the_list_alone() {
        let mock = mock();
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 3)])));
        let req = PullRequest { mode: SyncMode::JitMetadata, secrets: secrets(Some(TOKEN)), ..Default::default() };
        let batch = adapter(&mock).pull(&req).await.unwrap();
        assert_eq!(mock.runs().len(), 1, "no secret read");
        let item = &batch.items[0];
        assert_eq!((item.username.as_str(), item.password.as_str(), item.external_hash.as_str()), ("alice@example.com", JIT_PLACEHOLDER, "op:v3@vlt1"));
        assert_eq!(item.urls, vec!["https://github.com/login".to_owned()]);
        assert!(item.totp_uri.is_none() && item.notes.is_none());
        assert_eq!(bounded(batch).items.len(), 1, "kept through the registry's bounds");
    }

    #[tokio::test]
    async fn desktop_mode_signs_in_through_the_app_with_its_account() {
        let mock = mock();
        mock.push_ok(b"[]".to_vec());
        let req = PullRequest { settings: [("account".to_owned(), "my.1password.com".to_owned())].into_iter().collect(), secrets: secrets(None), ..Default::default() };
        adapter(&mock).pull(&req).await.unwrap();
        let runs = mock.runs();
        assert!(runs[0].env_keys.is_empty() && runs[0].args.contains(&"--account=my.1password.com".to_owned()));
        // A stray token or Connect server never reaches a desktop run; a
        // service account run never inherits a Connect server.
        let desktop = spec(&Auth::Desktop { account: None }, args(&["item", "list"]));
        assert!(desktop.env.is_empty());
        for key in [TOKEN_ENV, "OP_CONNECT_TOKEN", "OP_CONNECT_HOST"] {
            assert!(desktop.env_remove.contains(&key.to_owned()), "{key}");
        }
        let service = spec(&Auth::ServiceAccount(Zeroizing::new(TOKEN.into())), args(&["item", "list"]));
        assert!(service.env_remove.contains(&"OP_CONNECT_TOKEN".to_owned()) && !service.env_remove.contains(&TOKEN_ENV.to_owned()));
        assert_eq!(service.env.len(), 1);
        assert_eq!(service.env[0].1.as_str(), TOKEN);
        assert!(!format!("{service:?}").contains(TOKEN));
    }

    #[tokio::test]
    async fn a_credential_is_a_token_or_json_carrying_one_and_a_bad_one_is_refused() {
        assert_eq!(token_of(&format!("  {TOKEN}\n")).as_deref().map(String::as_str), Some(TOKEN));
        assert_eq!(token_of(&format!(r#"{{"service_account_token":"{TOKEN}"}}"#)).as_deref().map(String::as_str), Some(TOKEN));
        assert_eq!(token_of(&format!(r#"{{"token":"{TOKEN}"}}"#)).as_deref().map(String::as_str), Some(TOKEN));
        assert!(token_of("").is_none() && token_of("two words").is_none() && token_of("{}").is_none() && token_of("{not json").is_none());
        let settings = |mode: &str| -> BTreeMap<String, String> { [("mode".to_owned(), mode.to_owned())].into_iter().collect() };
        assert!(matches!(auth_of(&secrets(Some(TOKEN)), &BTreeMap::new()), Ok(Auth::ServiceAccount(_))));
        assert!(matches!(auth_of(&secrets(None), &BTreeMap::new()), Ok(Auth::Desktop { .. })));
        assert!(matches!(auth_of(&secrets(Some(TOKEN)), &settings("desktop")), Ok(Auth::Desktop { .. })));
        assert!(matches!(auth_of(&secrets(None), &settings("service_account")), Err(SyncError::BadCredential)));
        assert!(matches!(auth_of(&secrets(Some(TOKEN)), &settings("connect")), Err(SyncError::Invalid(_))));
        // There but no token: refused, never run as the desktop app.
        for bad in ["", "   ", "two words", "{not json", "{}", r#"{"token":""}"#, r#"{"other":"x"}"#] {
            assert!(matches!(auth_of(&secrets(Some(bad)), &BTreeMap::new()), Err(SyncError::BadCredential)), "{bad:?}");
            let mock = mock();
            let err = adapter(&mock).pull(&PullRequest { secrets: secrets(Some(bad)), ..Default::default() }).await.unwrap_err();
            assert_eq!(err, SyncError::BadCredential);
            assert!(mock.runs().is_empty(), "nothing run on a bad credential");
        }
    }

    #[tokio::test]
    async fn failures_map_to_fixed_codes() {
        let cases: Vec<(Result<CliOutput, CliError>, SyncError)> = vec![
            (failed("[ERROR] 2026/12/22 (401) Unauthorized: You aren't authorized to perform this action."), SyncError::BadCredential),
            (failed("[ERROR] invalid service account token"), SyncError::BadCredential),
            (failed("[ERROR] 2026/12/25 (403) Forbidden (Service Account Deleted)"), SyncError::BadCredential),
            (failed("[ERROR] 2026/12/25 User Deleted"), SyncError::BadCredential),
            (failed("[ERROR] 2026/12/25 failed to DecodeSACredentials"), SyncError::BadCredential),
            (failed("[ERROR] 2026/12/25 (403) Forbidden: vault access denied"), SyncError::NeedsPermission),
            (failed("[ERROR] You are not currently signed in."), SyncError::Locked),
            (failed("[ERROR] authorization prompt dismissed, please try again"), SyncError::Locked),
            (failed("[ERROR] (429) Too Many Requests: rate limit exceeded"), SyncError::Provider("rate_limited".into())),
            (failed("[ERROR] \"Work\" isn't a vault in this account: vault not found"), SyncError::Provider("op_not_found".into())),
            (failed("[ERROR] something else went wrong"), SyncError::Provider("op_failed".into())),
            (Err(CliError::TimedOut), SyncError::TimedOut),
            (Err(CliError::NotFound("op".into())), SyncError::Unavailable("op is not installed".into())),
        ];
        for (answer, want) in cases {
            let mock = mock();
            mock.push(answer);
            let err = adapter(&mock).pull(&PullRequest { secrets: secrets(Some(TOKEN)), ..Default::default() }).await.unwrap_err();
            assert_eq!(err, want);
            assert!(!err.to_string().contains("ERROR"), "never what op said");
            assert_safe_runs(&mock);
        }
        let mock = mock();
        mock.push_ok(b"not json".to_vec());
        assert_eq!(adapter(&mock).pull(&PullRequest { secrets: secrets(Some(TOKEN)), ..Default::default() }).await.unwrap_err(), unreadable());
    }

    #[tokio::test]
    async fn a_jit_fetch_finds_its_vault_and_reads_one_item() {
        let mock = mock();
        let list = bytes(&json!([listed("item1", "GitHub", "Work", 7)]));
        mock.push_ok(list.clone());
        mock.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        mock.push_ok(list);
        mock.push(failed("[ERROR] (401) Unauthorized"));
        let one = adapter(&mock);
        let req = |id: &str| JitFetchRequest { source_id: "vs_1p".into(), external_id: id.into(), vault: None, secrets: secrets(Some(TOKEN)), settings: BTreeMap::new() };
        let item = one.jit_fetch(&req("item1")).await.unwrap();
        assert_eq!((item.password.as_str(), item.external_hash.as_str()), (PASSWORD, "op:v7@vlt1"));
        assert_eq!(one.jit_fetch(&req("item9")).await.unwrap_err(), SyncError::NotFound, "listed nowhere");
        assert_eq!(one.jit_fetch(&req("item1")).await.unwrap_err(), SyncError::BadCredential);
        let runs = mock.runs();
        assert_eq!(runs[0].args, args(&["item", "list", "--categories", "Login", "--format", "json"]));
        assert_eq!(runs[1].args, args(&["item", "get", "item1", "--format", "json", "--vault=vlt1"]));
        assert_eq!(runs.len(), 4);
        // An id that could be read as a flag is refused before any run.
        assert!(matches!(one.jit_fetch(&req("--help")).await, Err(SyncError::Invalid(_))));
        assert_eq!(mock.runs().len(), 4);
        assert_safe_runs(&mock);
        // The source's vault setting is named as it is: no list read.
        let named = self::mock();
        named.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        let mut named_req = req("item1");
        named_req.settings.insert("vault".into(), "Work".into());
        adapter(&named).jit_fetch(&named_req).await.unwrap();
        assert_eq!(named.runs()[0].args, args(&["item", "get", "item1", "--format", "json", "--vault=Work"]));
        assert_safe_runs(&named);
        // The vault its last pull named (VS-1R3 X3): no list of every vault.
        let pulled = self::mock();
        pulled.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        adapter(&pulled).jit_fetch(&JitFetchRequest { vault: Some("Work".into()), ..req("item1") }).await.unwrap();
        assert_eq!(pulled.runs().iter().map(|run| run.args.clone()).collect::<Vec<_>>(), [args(&["item", "get", "item1", "--format", "json", "--vault=Work"])]);
        // The desktop app needs no vault named.
        let desktop = self::mock();
        desktop.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        adapter(&desktop).jit_fetch(&JitFetchRequest { secrets: secrets(None), ..req("item1") }).await.unwrap();
        assert_eq!(desktop.runs()[0].args, args(&["item", "get", "item1", "--format", "json"]));
    }

    #[tokio::test]
    async fn a_new_item_is_created_from_json_piped_in_its_vault() {
        let mock = mock();
        mock.push_ok(bytes(&full("newitem1", "Example", "Work", 1, NEW_PASSWORD)));
        let item = ExternalItem::new("", "Example").with(|i| {
            i.username = "bob@example.com".into();
            i.password = NEW_PASSWORD.into();
            i.urls = vec!["https://example.com/".into()];
            i.vault = Some("Work".into());
        });
        let outcome = adapter(&mock).push(&push_req(WritebackOp::Upsert, item, None, &ItemField::ALL)).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "newitem1".into(), new_hash: "op:v1@vlt1".into(), updated_at: Some(1_700_000_000_123) });
        let runs = mock.runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].args, args(&["item", "create", "--format", "json", "--vault=Work", "-"]));
        assert!(!runs[0].args.iter().any(|arg| arg.starts_with("--category")), "op refuses it beside a template that has one");
        assert!(mock.any_input_contains(br#""category":"LOGIN""#), "the template says it");
        assert!(mock.any_input_contains(NEW_PASSWORD.as_bytes()) && mock.any_input_contains(b"bob@example.com") && mock.any_input_contains(b"https://example.com/"));
        assert_safe_runs(&mock);
        // The source's vault where the item names none.
        let from_settings = self::mock();
        from_settings.push_ok(bytes(&full("newitem2", "Example", "Shared", 1, NEW_PASSWORD)));
        let mut req = push_req(WritebackOp::Upsert, ExternalItem::new("", "Example").with(|i| i.password = NEW_PASSWORD.into()), None, &ItemField::ALL);
        req.settings.insert("vault".into(), "Shared".into());
        adapter(&from_settings).push(&req).await.unwrap();
        assert!(from_settings.runs()[0].args.contains(&"--vault=Shared".to_owned()));
        // No vault known: refused, never left to op's default.
        let nowhere = self::mock();
        let err = adapter(&nowhere).push(&push_req(WritebackOp::Upsert, ExternalItem::new("", "Example").with(|i| i.password = NEW_PASSWORD.into()), None, &ItemField::ALL)).await.unwrap_err();
        assert_eq!(err, SyncError::Invalid("vault".into()));
        assert!(nowhere.runs().is_empty());
    }

    #[tokio::test]
    async fn a_change_to_an_existing_item_is_refused_before_anything_runs() {
        // `op` shows no passkey and a JSON edit would wipe it: never edited,
        // whatever the base, the fields changed or the sign-in.
        for (base, changed, token) in [
            (Some("op:v7@vlt1"), vec![ItemField::Password], Some(TOKEN)),
            (Some("op:v7"), vec![ItemField::Username, ItemField::Urls], Some(TOKEN)),
            (None, vec![ItemField::Label], Some(TOKEN)),
            (Some("op:v7@vlt1"), ItemField::ALL.to_vec(), None),
        ] {
            let mock = mock();
            let item = ExternalItem::new("item1", "GitHub").with(|i| i.password = NEW_PASSWORD.into());
            let mut req = push_req(WritebackOp::Upsert, item, base, &changed);
            req.secrets = secrets(token);
            let err = adapter(&mock).push(&req).await.unwrap_err();
            assert_eq!(err, SyncError::Invalid(EDIT_UNSAFE.into()));
            assert_eq!(err.code(), "invalid");
            assert!(mock.runs().is_empty(), "nothing run, nothing written");
            assert!(!mock.any_input_contains(NEW_PASSWORD.as_bytes()));
        }
        // An id that is no id is still refused as one.
        let mock = mock();
        let bad = adapter(&mock).push(&push_req(WritebackOp::Upsert, ExternalItem::new("--help", "x"), None, &[ItemField::Password])).await.unwrap_err();
        assert_eq!(bad, SyncError::Invalid("external_id".into()));
        assert!(mock.runs().is_empty());
    }

    /// #90443: an item with more urls than a pull carries loses none of them to
    /// a change of its urls here, which is refused before anything runs, told
    /// what Pill had or not. A new item's are all within what a pull carries.
    #[tokio::test]
    async fn an_oversized_items_urls_are_never_written_over() {
        let web = |n: usize| format!("https://h{n}.example/");
        let mut doc = full("item1", "GitHub", "Work", 7, PASSWORD);
        doc["urls"] = (0..crate::URLS_MOST + 3).map(|n| json!({ "href": web(n), "primary": n == 0 })).collect();
        let pulled = item_of(&doc, SALT).unwrap();
        let had: Vec<String> = crate::urls_kept(&pulled.urls).collect();
        assert_eq!((pulled.urls.len(), had.len()), (crate::URLS_MOST + 3, crate::URLS_MOST), "the premise");
        let added = [&had[1..], &["https://new.example/".to_owned()]].concat();
        for urls in [had[1..].to_vec(), added.clone()] {
            for given in [None, Some(crate::url_fingerprints(SALT, &had))] {
                for token in [Some(TOKEN), None] {
                    let mock = mock();
                    let item = pulled.clone().with(|i| i.urls = urls.clone());
                    let req = PushRequest { urls_given: given.clone(), secrets: secrets(token), ..push_req(WritebackOp::Upsert, item, Some(&pulled.external_hash), &[ItemField::Urls]) };
                    assert_eq!(adapter(&mock).push(&req).await.unwrap_err(), SyncError::Invalid(EDIT_UNSAFE.into()));
                    assert!(mock.runs().is_empty(), "nothing run, nothing written");
                }
            }
        }
        let mock = mock();
        mock.push_ok(bytes(&full("newitem1", "Example", "Work", 1, NEW_PASSWORD)));
        let item = ExternalItem::new("", "Example").with(|i| {
            i.urls = added.clone();
            i.vault = Some("Work".into());
        });
        adapter(&mock).push(&push_req(WritebackOp::Upsert, item.clone(), None, &ItemField::ALL)).await.unwrap();
        assert!(added.iter().all(|url| mock.any_input_contains(url.as_bytes())), "every one sent");
        let mut made = json!({ "id": "newitem1", "title": "Example" });
        patch(&mut made, &item, &[ItemField::Urls].into_iter().collect());
        assert_eq!(crate::urls_kept(&urls_of(&made)).collect::<Vec<_>>(), added, "the next pull carries every one");
    }

    #[tokio::test]
    async fn a_stale_delete_comes_back_as_a_conflict_unrun() {
        let mock = mock();
        mock.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        let delete = |base: Option<&str>| push_req(WritebackOp::Delete, ExternalItem::new("item1", "GitHub"), base, &[]);
        match adapter(&mock).push(&delete(Some("op:v6@vlt1"))).await.unwrap() {
            PushOutcome::Conflict { upstream } => assert_eq!((upstream.password.as_str(), upstream.external_hash.as_str()), (PASSWORD, "op:v7@vlt1")),
            other => panic!("{other:?}"),
        }
        assert_eq!(mock.runs().len(), 1, "read, never deleted");
        // No base at all is never taken as current (its vault looked up).
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7)])));
        mock.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        assert!(matches!(adapter(&mock).push(&delete(None)).await.unwrap(), PushOutcome::Conflict { .. }));
        assert!(!mock.runs().iter().any(|run| run.args.get(1).map(String::as_str) == Some("delete")));
        // Its keyed fingerprint is a base too (its vault looked up).
        let doc = full("item1", "GitHub", "Work", 7, PASSWORD);
        let fingerprint = item_hash(SALT, &item_of(&doc, SALT).unwrap());
        mock.push_ok(bytes(&json!([listed("item1", "GitHub", "Work", 7)])));
        mock.push_ok(bytes(&doc));
        mock.push_ok(Vec::new());
        assert!(matches!(adapter(&mock).push(&delete(Some(&fingerprint))).await.unwrap(), PushOutcome::Applied { .. }));
        assert_eq!(mock.runs().last().unwrap().args, args(&["item", "delete", "item1", "--archive", "--vault=vlt1"]));
        assert_safe_runs(&mock);
        // Revisions: the vault carried and read back, the version compared.
        assert_eq!(vault_of_revision("op:v7@vlt1"), Some("vlt1"));
        assert_eq!(vault_of_revision("op:v7@--help"), None, "never a flag");
        assert_eq!(vault_of_revision("op:v7"), None);
        assert_eq!(version_of_revision("op:v7@vlt1"), Some("op:v7"));
        assert_eq!(version_of_revision("h1:abc"), None);
        let upstream = item_of(&full("item1", "GitHub", "Work", 7, PASSWORD), SALT).unwrap();
        assert!(base_matches(Some("op:v7"), &upstream, SALT) && base_matches(Some("op:v7@vlt1"), &upstream, SALT));
        assert!(!base_matches(Some("op:v70@vlt1"), &upstream, SALT) && !base_matches(Some(""), &upstream, SALT) && !base_matches(None, &upstream, SALT));
    }

    #[tokio::test]
    async fn a_delete_archives_only_on_the_current_revision() {
        let mock = mock();
        mock.push_ok(bytes(&full("item1", "GitHub", "Work", 7, PASSWORD)));
        mock.push_ok(Vec::new());
        let one = adapter(&mock);
        let delete = |base: &str| push_req(WritebackOp::Delete, ExternalItem::new("item1", "GitHub"), Some(base), &[]);
        let outcome = one.push(&delete("op:v7@vlt1")).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "item1".into(), new_hash: String::new(), updated_at: None });
        assert_eq!(mock.runs()[1].args, args(&["item", "delete", "item1", "--archive", "--vault=vlt1"]));
        mock.push_ok(bytes(&full("item1", "GitHub", "Work", 9, PASSWORD)));
        assert!(matches!(one.push(&delete("op:v7@vlt1")).await.unwrap(), PushOutcome::Conflict { .. }));
        assert_eq!(mock.runs().len(), 3, "a conflicting delete never runs");
        mock.push(failed("[ERROR] \"item1\" isn't an item."));
        assert!(matches!(one.push(&delete("op:v7@vlt1")).await.unwrap(), PushOutcome::Applied { .. }), "gone already");
        // Only op's word that the item is none: a vault it cannot find is
        // no deleted item.
        mock.push(failed("[ERROR] vault not found"));
        assert_eq!(one.push(&delete("op:v7@vlt1")).await.unwrap_err(), SyncError::Provider("op_not_found".into()));
        // Listed nowhere (no vault carried): gone already too.
        mock.push_ok(b"[]".to_vec());
        assert!(matches!(one.push(&delete("op:v7")).await.unwrap(), PushOutcome::Applied { .. }));
        assert!(matches!(one.push(&push_req(WritebackOp::Delete, ExternalItem::new("", "GitHub"), None, &[])).await, Err(SyncError::Invalid(_))));
        assert_safe_runs(&mock);
    }

    #[test]
    fn a_patch_keeps_what_pill_does_not_and_sets_what_it_does() {
        let mut doc = full("item1", "GitHub", "Work", 7, PASSWORD);
        let item = ExternalItem::new("item1", "GitHub").with(|i| {
            i.urls = vec!["https://gitlab.com/".into(), "https://gitlab.com/".into()];
            i.totp_uri = None;
            i.notes = Some("new notes".into());
        });
        patch(&mut doc, &item, &[ItemField::Urls, ItemField::TotpUri, ItemField::Notes].into_iter().collect());
        let urls = doc["urls"].as_array().unwrap();
        assert_eq!(urls.len(), 2);
        assert_eq!((urls[0]["href"].as_str(), urls[0]["primary"].as_bool()), (Some("https://gitlab.com/"), Some(true)));
        assert_eq!((urls[1]["href"].as_str(), urls[1]["label"].as_str(), urls[1]["primary"].as_bool()), (Some("android://com.github.app"), Some("app"), Some(false)));
        let fields = doc["fields"].as_array().unwrap();
        assert!(!fields.iter().any(|f| f["type"] == "OTP"), "a cleared TOTP key is taken out");
        assert!(fields.iter().any(|f| f["purpose"] == "NOTES" && f["value"] == "new notes"));
        assert!(fields.iter().any(|f| f["value"] == "4242-custom"), "a custom field kept");
        // A TOTP key set where there is none, and on one already there.
        let mut bare = json!({ "title": "x", "fields": [] });
        patch(&mut bare, &ExternalItem::new("", "x").with(|i| i.totp_uri = Some("otpauth://totp/x?secret=ABC".into())), &[ItemField::TotpUri].into_iter().collect());
        assert_eq!(bare["fields"][0]["type"], "OTP");
        let mut doc = full("item1", "GitHub", "Work", 7, PASSWORD);
        patch(&mut doc, &ExternalItem::new("", "x").with(|i| i.totp_uri = Some("otpauth://totp/x?secret=NEW".into())), &[ItemField::TotpUri].into_iter().collect());
        let otp = doc["fields"].as_array().unwrap().iter().find(|f| f["type"] == "OTP").unwrap();
        assert_eq!(otp["value"], "otpauth://totp/x?secret=NEW");
        assert!(otp.get("totp").is_none(), "the old code never sent back");
    }

    #[test]
    fn totp_keys_and_times_read() {
        assert_eq!(otp_uri("jbsw y3dp ehpk 3pxp", "My Site").as_deref(), Some("otpauth://totp/My%20Site?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(otp_uri("OTPAUTH://totp/x?secret=A", "t").as_deref(), Some("OTPAUTH://totp/x?secret=A"));
        assert_eq!(otp_uri("not base32!", "t"), None);
        assert_eq!(otp_uri("  ", "t"), None);
        assert_eq!(rfc3339_millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_millis("2023-11-14T22:13:20Z"), Some(1_700_000_000_000));
        assert_eq!(rfc3339_millis("2023-11-14T22:13:20.5Z"), Some(1_700_000_000_500));
        assert_eq!(rfc3339_millis("2023-11-15T02:13:20.123456789+04:00"), Some(1_700_000_000_123));
        assert_eq!(rfc3339_millis("1969-12-31T23:59:59Z"), Some(-1000));
        assert_eq!(rfc3339_millis("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        for bad in ["", "yesterday", "2023-13-01T00:00:00Z", "2023-11-14T22:13:20", "2023-11-14T22:13:20.Z", "2023-11-14T22:13:20+0400"] {
            assert_eq!(rfc3339_millis(bad), None, "{bad}");
        }
    }
}
