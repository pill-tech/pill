//! Keeper (VS-2E), through Keeper Secrets Manager's CLI (`ksm`, 1.5) and a
//! zero-knowledge application config: runs on the hub, 24/7, **pull and
//! live fetch only**.
//!
//! - **Read-only**: `ksm secret update` takes a record's values on its
//!   argument list alone, and `secret add` has no input but a file or an
//!   editor, so Pill never writes to Keeper through `ksm`: a write-back is
//!   refused ([`SyncError::ReadOnly`]) before anything runs. Two-way waits
//!   on a hub-native Keeper Secrets Manager client.
//! - **Credential**: the source's `credential` is the KSM application's
//!   config, base64 (`eyJ...`, as `ksm profile export` prints it), its raw
//!   JSON (`{"hostname": .., "clientId": .., "privateKey": .., "appKey": ..}`,
//!   base64-encoded here), or either inside `{"config": ".."}` /
//!   `{"ksm_config": ".."}`. It reaches `ksm` only in its `KSM_CONFIG`
//!   environment variable (held in memory there, never written), never its
//!   argument list or a file; every run passes `--no-cache`, so no record
//!   cache is written either. A one-time access token (`US:..`,
//!   `{"token": ".."}`) is refused with `ksm_one_time_token`: redeeming it
//!   here would spend it with nowhere to keep the config it makes.
//! - **Pull**: `ksm secret list --json` names the records (`uid`, `title`,
//!   `record_type`); the logins are read whole with
//!   `ksm secret get --uid=.. --json`, a batch at a time, and a batch that
//!   fails fails the pull (`ksm` answers what it found and errs only when
//!   it found none). Each login's `login`, `password`, `url` (and
//!   `url`-typed custom fields), `oneTimeCode` and `notes` are kept.
//! - **Folders**: `ksm` prints no record's folder, so a source scoped to
//!   vaults (Keeper folder uids) lists each folder on its own
//!   (`--folder=.. --recursive`), and an item's vault is the folder it was
//!   listed in.
//! - **Revisions**: `ksm` prints no record revision or time, so an item's
//!   revision is its keyed fingerprint ([`item_hash`]) alone.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use serde_json::{Map, Value};
use zeroize::{Zeroize, Zeroizing};

use crate::cli::{CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

/// The CLI's program name.
pub const KSM: &str = "ksm";
/// Where the application's config goes: `ksm`'s own environment variable.
pub const CONFIG_ENV: &str = "KSM_CONFIG";
/// Records read whole per `ksm secret get`.
pub const GET_BATCH: usize = 50;
/// The record type synced.
const LOGIN: &str = "login";

/// Keeper's adapter: `ksm`, run by its [`CommandRunner`].
#[derive(Clone)]
pub struct KeeperAdapter {
    runner: Arc<dyn CommandRunner>,
}

impl Default for KeeperAdapter {
    /// The system's runner, as built by its own `Default`, so the hub's
    /// master key ([`crate::cli::PILL_SECRET_ENV`]) never reaches `ksm`.
    fn default() -> KeeperAdapter {
        KeeperAdapter { runner: Arc::new(SystemCommandRunner::default()) }
    }
}

impl fmt::Debug for KeeperAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeeperAdapter").finish_non_exhaustive()
    }
}

impl KeeperAdapter {
    /// Running `ksm` through `runner` (a test's script).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> KeeperAdapter {
        KeeperAdapter { runner }
    }

    /// One run of `ksm`; a run that exits non-zero is read for why.
    async fn run(&self, spec: CliSpec) -> Result<CliOutput, SyncError> {
        let out = self.runner.run(&spec).await?;
        if !out.success() {
            return Err(failure(&out));
        }
        Ok(out)
    }

    /// Records read whole, by uid, a batch at a time. A batch that fails
    /// fails them all: one record deleted since is simply not in its answer.
    async fn get_records(&self, config: &Zeroizing<String>, uids: &[String]) -> Result<Vec<WipedJson>, SyncError> {
        let mut records = Vec::new();
        for batch in uids.chunks(GET_BATCH) {
            let out = self.run(get_spec(config, batch)).await?;
            records.extend(records_of(read_json(&out)?));
        }
        Ok(records)
    }

    /// The login uids `folder` (or the whole application) lists.
    async fn list_logins(&self, config: &Zeroizing<String>, folder: Option<&str>) -> Result<Vec<String>, SyncError> {
        let listed = records_of(read_json(&self.run(list_spec(config, folder)).await?)?);
        Ok(listed.iter().filter(|record| type_is_login_or_unsaid(&record.0)).filter_map(|record| record_uid(&record.0)).collect())
    }
}

#[async_trait]
impl VaultSyncAdapter for KeeperAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::Keeper
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: false, supports_jit: true, supports_hub_cloud: true, supports_machine_local: false, default_locality: SyncLocality::Hub }
    }

    async fn probe(&self, _ctx: &ProbeContext) -> ProbeResult {
        let (state, detail) = match self.runner.which(KSM) {
            Some(_) => (ProbeState::Ready, None),
            None => (ProbeState::Missing, Some("ksm_cli_missing".to_owned())),
        };
        ProviderProbe { provider: self.provider(), state, detail, supports_writeback: false, node: None }
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let config = ksm_config(req.secrets.credential.as_ref())?;
        // The folders scoped (each checked before anything runs), or the
        // whole application.
        let mut folders: Vec<Option<String>> = Vec::new();
        for vault in &req.scope.vaults {
            let folder = vault.trim();
            if !uid_ok(folder) {
                return Err(SyncError::Invalid("ksm_folder_uid".into()));
            }
            if !folders.iter().flatten().any(|seen| seen == folder) {
                folders.push(Some(folder.to_owned()));
            }
        }
        if folders.is_empty() {
            folders.push(None);
        }
        // Each login once, in the first folder that lists it.
        let mut folder_of: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut uids = Vec::new();
        for folder in &folders {
            for uid in self.list_logins(&config, folder.as_deref()).await? {
                if let std::collections::btree_map::Entry::Vacant(slot) = folder_of.entry(uid.clone()) {
                    slot.insert(folder.clone());
                    uids.push(uid);
                }
            }
        }
        let records = self.get_records(&config, &uids).await?;
        // The scope's vaults as listed (trimmed, each once).
        let scope = VaultSourceScope { vaults: folders.iter().flatten().cloned().collect(), ..req.scope.clone() };
        let mut taken = BTreeSet::new();
        let mut items = Vec::new();
        for record in &records {
            let Some(mut item) = item_of(&record.0, &req.secrets.salt) else { continue };
            let Some(folder) = folder_of.get(&item.external_id) else { continue };
            if !taken.insert(item.external_id.clone()) {
                continue;
            }
            item.vault = folder.clone();
            if scope_takes(&scope, &item) {
                items.push(item);
            }
        }
        Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() })
    }

    /// Never written through `ksm` (its updates take values on the argument
    /// list): refused before anything runs.
    async fn push(&self, _req: &PushRequest) -> Result<PushOutcome, SyncError> {
        Err(SyncError::ReadOnly)
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let config = ksm_config(req.secrets.credential.as_ref())?;
        let uid = req.external_id.trim();
        if !uid_ok(uid) {
            return Err(SyncError::Invalid("bad_external_id".into()));
        }
        let records = self.get_records(&config, &[uid.to_owned()]).await?;
        let record = records.iter().find(|record| record_uid(&record.0).as_deref() == Some(uid)).ok_or(SyncError::NotFound)?;
        item_of(&record.0, &req.secrets.salt).map(Zeroizing::new).ok_or_else(|| SyncError::Provider("not_a_login".into()))
    }
}

// ---- The `ksm` commands -------------------------------------------------

/// `ksm --no-cache` and `args`, the config in its environment.
fn ksm(config: &Zeroizing<String>, args: impl IntoIterator<Item = String>) -> CliSpec {
    let mut all = vec!["--no-cache".to_owned()];
    all.extend(args);
    CliSpec::new(KSM, all).env(CONFIG_ENV, config.clone())
}

/// The records the application may read (in `folder` and below, if
/// named), as JSON.
pub fn list_spec(config: &Zeroizing<String>, folder: Option<&str>) -> CliSpec {
    let mut args = vec!["secret".to_owned(), "list".to_owned()];
    if let Some(folder) = folder {
        args.push(format!("--folder={folder}"));
        args.push("--recursive".to_owned());
    }
    args.push("--json".to_owned());
    ksm(config, args)
}

/// The records named, read whole, as JSON. Each uid joined to its flag
/// (`--uid=..`): a uid may begin with `-`.
pub fn get_spec(config: &Zeroizing<String>, uids: &[String]) -> CliSpec {
    let mut args = vec!["secret".to_owned(), "get".to_owned()];
    args.extend(uids.iter().map(|uid| format!("--uid={uid}")));
    args.push("--json".to_owned());
    ksm(config, args)
}

// ---- The credential -----------------------------------------------------

/// The application's config as `KSM_CONFIG` takes it (base64), read from
/// the source's credential in any of its forms.
pub fn ksm_config(credential: Option<&Zeroizing<String>>) -> Result<Zeroizing<String>, SyncError> {
    let text = credential.map(|credential| credential.trim()).filter(|text| !text.is_empty()).ok_or(SyncError::BadCredential)?;
    config_of(text, true)
}

fn config_of(text: &str, may_wrap: bool) -> Result<Zeroizing<String>, SyncError> {
    let text = text.trim();
    if text.starts_with('{') {
        let json = WipedJson(serde_json::from_str(text).map_err(|_| SyncError::BadCredential)?);
        let Value::Object(object) = &json.0 else { return Err(SyncError::BadCredential) };
        if object.contains_key("clientId") || object.contains_key("privateKey") {
            if !raw_config_ok(object) {
                return Err(SyncError::BadCredential);
            }
            return Ok(Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(text.as_bytes())));
        }
        if may_wrap {
            if let Some(inner) = ["config", "ksm_config"].iter().find_map(|key| object.get(*key).and_then(Value::as_str)) {
                return config_of(inner, false);
            }
            if ["token", "one_time_token", "ksm_token"].iter().any(|key| object.contains_key(*key)) {
                return Err(one_time_token());
            }
        }
        return Err(SyncError::BadCredential);
    }
    // A one-time access token: a region and a key (`US:...`); no base64
    // config holds a colon.
    if text.contains(':') {
        return Err(one_time_token());
    }
    let decoded = [&base64::engine::general_purpose::STANDARD, &base64::engine::general_purpose::URL_SAFE, &base64::engine::general_purpose::STANDARD_NO_PAD, &base64::engine::general_purpose::URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(text.as_bytes()).ok())
        .map(Zeroizing::new)
        .ok_or(SyncError::BadCredential)?;
    let json = WipedJson(serde_json::from_slice(&decoded).map_err(|_| SyncError::BadCredential)?);
    match &json.0 {
        // Re-encoded in standard base64 (url-safe or unpadded taken too).
        Value::Object(object) if raw_config_ok(object) => Ok(Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&decoded[..]))),
        _ => Err(SyncError::BadCredential),
    }
}

/// A config has at least its application's client id and private key.
fn raw_config_ok(object: &Map<String, Value>) -> bool {
    ["clientId", "privateKey"].iter().all(|key| object.get(*key).and_then(Value::as_str).is_some_and(|value| !value.trim().is_empty()))
}

fn one_time_token() -> SyncError {
    SyncError::Invalid("ksm_one_time_token".into())
}

// ---- Reading `ksm` ------------------------------------------------------

/// JSON whose every string is wiped when it goes (a record holds values).
struct WipedJson(Value);

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        Value::Object(object) => object.values_mut().for_each(wipe),
        _ => {}
    }
}

impl Drop for WipedJson {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn read_json(out: &CliOutput) -> Result<WipedJson, SyncError> {
    out.stdout_json().map(WipedJson)
}

/// The records a `ksm` answer holds: a list (several), or one object (one
/// uid asked for); anything else holds none.
fn records_of(mut json: WipedJson) -> Vec<WipedJson> {
    match std::mem::take(&mut json.0) {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|mut item| {
                if item.is_object() {
                    Some(WipedJson(item))
                } else {
                    wipe(&mut item);
                    None
                }
            })
            .collect(),
        object @ Value::Object(_) => vec![WipedJson(object)],
        mut other => {
            wipe(&mut other);
            Vec::new()
        }
    }
}

fn str_at<'a>(record: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| record.get(*key).and_then(Value::as_str)).map(str::trim).filter(|text| !text.is_empty())
}

/// A Keeper uid as it may be passed on: url-safe base64, at most 64.
fn uid_ok(uid: &str) -> bool {
    (1..=64).contains(&uid.len()) && uid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn record_uid(record: &Value) -> Option<String> {
    str_at(record, &["uid"]).filter(|uid| uid_ok(uid)).map(str::to_owned)
}

/// `type` in `get`, `record_type` in `list`.
fn record_type(record: &Value) -> Option<&str> {
    str_at(record, &["type", "record_type"])
}

fn type_is_login_or_unsaid(record: &Value) -> bool {
    record_type(record).is_none_or(|kind| kind.eq_ignore_ascii_case(LOGIN))
}

/// A field's values as text: `value` a list of strings or one string.
fn values(field: &Value) -> Vec<&str> {
    match field.get("value") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(text)) => vec![text.as_str()],
        _ => Vec::new(),
    }
}

fn field_type(field: &Value) -> Option<&str> {
    field.get("type").and_then(Value::as_str)
}

fn fields<'a>(record: &'a Value, key: &'static str) -> impl Iterator<Item = &'a Value> {
    record.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// The first non-empty value of the standard field of `kind`.
fn first_value<'a>(record: &'a Value, kind: &str) -> Option<&'a str> {
    fields(record, "fields").filter(|field| field_type(field) == Some(kind)).flat_map(values).map(str::trim).find(|value| !value.is_empty())
}

/// The record's urls: its `url` field's, then its `url`-typed custom
/// fields', each once.
fn urls_of(record: &Value) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for key in ["fields", "custom"] {
        for field in fields(record, key).filter(|field| field_type(field) == Some("url")) {
            for url in values(field).into_iter().map(str::trim).filter(|url| !url.is_empty()) {
                if !urls.iter().any(|seen| seen == url) {
                    urls.push(url.to_owned());
                }
            }
        }
    }
    urls
}

/// A one-time code as an `otpauth://` URI: kept as it is, or a base32 seed
/// made one.
pub fn normalize_totp(value: &str, label: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value.get(..10).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://")) {
        return Some(value.to_owned());
    }
    let seed: Zeroizing<String> = Zeroizing::new(value.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect());
    let seed_body = seed.trim_end_matches('=');
    if seed_body.is_empty() || !seed_body.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)) {
        return None;
    }
    let label: String = label.trim().bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let label = if label.is_empty() { "Keeper".to_owned() } else { label };
    Some(format!("otpauth://totp/{label}?secret={seed_body}"))
}

/// A login record read as an item (its vault the caller's to say); none
/// if it is not a login. Its revision is its keyed fingerprint.
fn item_of(record: &Value, salt: &[u8]) -> Option<ExternalItem> {
    if !type_is_login_or_unsaid(record) {
        return None;
    }
    let uid = record_uid(record)?;
    let title = str_at(record, &["title"]).unwrap_or_default().to_owned();
    let mut item = ExternalItem::new(uid, title);
    item.kind = pill_proto::vault::SecretKind::Password;
    item.username = first_value(record, "login").unwrap_or_default().to_owned();
    item.password = fields(record, "fields").filter(|field| field_type(field) == Some("password")).flat_map(values).find(|value| !value.is_empty()).unwrap_or_default().to_owned();
    item.urls = urls_of(record);
    item.totp_uri = first_value(record, "oneTimeCode").and_then(|code| normalize_totp(code, &item.label));
    item.notes = record.get("notes").and_then(Value::as_str).filter(|notes| !notes.is_empty()).map(str::to_owned);
    item.external_hash = item_hash(salt, &item);
    Some(item)
}

/// Why a run failed, from its standard error alone (its output may be a
/// vault): a fixed code, never its text.
fn failure(out: &CliOutput) -> SyncError {
    let mut said = Zeroizing::new(out.stderr.to_vec());
    said.make_ascii_lowercase();
    let has = |needle: &str| said.windows(needle.len()).any(|window| window == needle.as_bytes());
    // Keeper's own refusals of the application, anchored so a TLS
    // "certificate has expired" is never taken for one.
    const CREDENTIAL: [&str; 3] = ["error: access_denied", "signature is invalid", "invalid_client"];
    if CREDENTIAL.iter().any(|needle| has(needle)) {
        return SyncError::BadCredential;
    }
    // `secret get` with none of the uids found.
    if has("cannot find requested record") || has("cannot find a record for uid") {
        return SyncError::NotFound;
    }
    if has("throttled") || has("too many requests") {
        return SyncError::Provider("throttled".into());
    }
    if has("timed out") {
        return SyncError::TimedOut;
    }
    SyncError::Provider("ksm_failed".into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::cli::{CliError, MockCommandRunner};

    const CONFIG_JSON: &str = r#"{"hostname":"keepersecurity.com","clientId":"cid-SECRET-1","privateKey":"pk-SECRET-2","appKey":"ak-SECRET-3","serverPublicKeyId":"10"}"#;
    const PASSWORD: &str = "hunter2-SECRET-pw";
    const SEED: &str = "JBSWY3DPEHPK3PXP";
    const SALT: &[u8] = b"salt";
    /// `ksm secret get` with none of its uids found (`secret.py`).
    const NONE_FOUND: &str = "Cannot find requested record(s).\n";

    fn config_b64() -> String {
        base64::engine::general_purpose::STANDARD.encode(CONFIG_JSON)
    }

    fn secrets(credential: &str) -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: Some(Zeroizing::new(credential.to_owned())) }
    }

    fn setup() -> (Arc<MockCommandRunner>, KeeperAdapter) {
        let mock = Arc::new(MockCommandRunner::new().installed(KSM));
        let adapter = KeeperAdapter::with_runner(mock.clone());
        (mock, adapter)
    }

    /// A login as `ksm secret get --json` prints it (1.5): no folder, no
    /// revision, no time.
    fn record(uid: &str, title: &str, password: &str, url: &str) -> Value {
        json!({
            "uid": uid,
            "title": title,
            "type": "login",
            "notes": "a note",
            "fields": [
                { "label": "login", "type": "login", "value": ["alice@example.com"] },
                { "label": "password", "type": "password", "value": [password] },
                { "label": "url", "type": "url", "value": [url] },
                { "label": "oneTimeCode", "type": "oneTimeCode", "value": [SEED] },
                { "label": "fileRef", "type": "fileRef", "value": ["FILE_ref_1"] },
            ],
            "custom": [
                { "label": "Recovery", "type": "text", "value": ["keep-me"] },
                { "label": "Gist", "type": "url", "value": ["https://gist.github.com/"] },
                { "label": "App", "type": "url", "value": ["androidapp://com.example.app"] },
            ],
            "files": [],
            "links": [],
        })
    }

    /// `ksm secret list --json`'s shape.
    fn list_of(entries: &[(&str, &str)]) -> Vec<u8> {
        serde_json::to_vec(&entries.iter().map(|(uid, kind)| json!({ "uid": uid, "title": uid, "record_type": kind })).collect::<Vec<_>>()).unwrap()
    }

    fn pull_req(credential: &str) -> PullRequest {
        PullRequest { source_id: "vs_k".into(), secrets: secrets(credential), ..Default::default() }
    }

    fn fail(stderr: &str) -> Result<CliOutput, CliError> {
        let mut out = CliOutput::new(1, Vec::new());
        out.stderr = Zeroizing::new(stderr.as_bytes().to_vec());
        Ok(out)
    }

    /// No secret ever reached the argument list, the config went only in
    /// `KSM_CONFIG`, and every run was `ksm --no-cache`.
    fn assert_clean(mock: &MockCommandRunner) {
        for secret in [CONFIG_JSON, config_b64().as_str(), "cid-SECRET-1", "pk-SECRET-2", PASSWORD, SEED] {
            mock.assert_never_in_args(secret);
        }
        for run in mock.runs() {
            assert_eq!(run.program, KSM);
            assert_eq!(run.args.first().map(String::as_str), Some("--no-cache"), "{:?}", run.args);
            assert_eq!(run.env_keys, vec![CONFIG_ENV.to_owned()], "the config in its env var, alone");
            assert_eq!(run.stdin_bytes, None);
        }
    }

    #[test]
    fn read_only_hub_capabilities_on_the_default_runner() {
        let adapter = KeeperAdapter::default();
        assert_eq!(adapter.provider(), VaultProvider::Keeper);
        let caps = adapter.capabilities();
        assert!(!caps.supports_writeback && caps.supports_jit && caps.supports_hub_cloud && !caps.supports_machine_local);
        assert_eq!(caps.default_locality, SyncLocality::Hub);
        let system = SystemCommandRunner::default();
        for key in crate::cli::PILL_SECRET_ENV {
            assert!(system.env_remove.iter().any(|removed| removed == key));
        }
        assert!(!format!("{adapter:?}").is_empty());
    }

    #[tokio::test]
    async fn probe_finds_ksm_or_says_it_is_missing() {
        let (_, adapter) = setup();
        let probe = adapter.probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probe.state, probe.detail, probe.supports_writeback), (ProbeState::Ready, None, false));
        let bare = KeeperAdapter::with_runner(Arc::new(MockCommandRunner::new()));
        let probe = bare.probe(&ProbeContext::here(true, false)).await;
        assert_eq!((probe.state, probe.detail.as_deref()), (ProbeState::Missing, Some("ksm_cli_missing")));
    }

    #[tokio::test]
    async fn push_is_refused_read_only_without_running_anything() {
        let (mock, adapter) = setup();
        for op in [WritebackOp::Upsert, WritebackOp::Delete] {
            for id in ["", "REC_1"] {
                let req = PushRequest {
                    source_id: "vs_k".into(),
                    op,
                    item: ExternalItem::new(id, "GitHub").with(|i| i.password = PASSWORD.into()),
                    base_revision: Some("h1:abc".into()),
                    changed: pill_proto::vault::ItemField::ALL.into_iter().collect(),
                    urls_given: None,
                    secrets: secrets(&config_b64()),
                    settings: Default::default(),
                };
                assert_eq!(adapter.push(&req).await, Err(SyncError::ReadOnly));
            }
        }
        assert!(mock.runs().is_empty(), "nothing ran");
        // The registry refuses it too, from the capabilities alone.
        let mut registry = ProviderRegistry::empty();
        registry.register(Box::new(adapter));
        let req = PushRequest { source_id: "vs_k".into(), op: WritebackOp::Upsert, item: ExternalItem::new("REC_1", "x"), base_revision: None, changed: Default::default(), urls_given: None, secrets: secrets(&config_b64()), settings: Default::default() };
        assert_eq!(registry.push(crate::SyncLocality::Hub, VaultProvider::Keeper, &req).await, Err(SyncError::ReadOnly));
        assert!(mock.runs().is_empty());
    }

    #[test]
    fn every_credential_form_becomes_one_base64_config() {
        let b64 = config_b64();
        let wrap = |text: &str| Zeroizing::new(text.to_owned());
        assert_eq!(ksm_config(Some(&wrap(&b64))).unwrap().as_str(), b64);
        assert_eq!(ksm_config(Some(&wrap(&format!("  {b64}\n")))).unwrap().as_str(), b64);
        assert_eq!(ksm_config(Some(&wrap(CONFIG_JSON))).unwrap().as_str(), b64, "raw JSON is base64-encoded");
        assert_eq!(ksm_config(Some(&wrap(&json!({ "config": b64 }).to_string()))).unwrap().as_str(), b64);
        assert_eq!(ksm_config(Some(&wrap(&json!({ "ksm_config": CONFIG_JSON }).to_string()))).unwrap().as_str(), b64);
        let url_safe = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(CONFIG_JSON);
        assert_eq!(ksm_config(Some(&wrap(&url_safe))).unwrap().as_str(), b64, "re-encoded as standard base64");
        for bad in ["", "   ", "not base64 at all!", "e30=", r#"{"hostname":"x"}"#, r#"{"config":{"nested":1}}"#, "{broken"] {
            assert_eq!(ksm_config(Some(&wrap(bad))), Err(SyncError::BadCredential), "{bad}");
        }
        assert_eq!(ksm_config(None), Err(SyncError::BadCredential));
        let token = Err(SyncError::Invalid("ksm_one_time_token".into()));
        assert_eq!(ksm_config(Some(&wrap("US:Ab12Cd34Ef56Gh78Ij90Kl12Mn34Op56Qr78St90"))), token);
        assert_eq!(ksm_config(Some(&wrap(r#"{"token":"US:abc"}"#))), token);
    }

    #[tokio::test]
    async fn a_live_fetch_pull_carries_no_value() {
        let (mock, adapter) = setup();
        let answers = || {
            mock.push_ok(list_of(&[("REC_1", "login")]));
            mock.push_ok(serde_json::to_vec(&json!([record("REC_1", "GitHub", PASSWORD, "https://github.com/login")])).unwrap());
        };
        let req = pull_req(&config_b64());
        answers();
        let mirrored = adapter.pull(&req).await.unwrap();
        answers();
        assert_live_pull_carries_no_value(adapter, req, &mirrored, &[PASSWORD, SEED, "a note"]).await;
        assert_clean(&mock);
    }

    #[tokio::test]
    async fn pull_lists_then_reads_logins_whole() {
        let (mock, adapter) = setup();
        mock.push_ok(list_of(&[("REC_1", "login"), ("REC_card", "bankCard"), ("REC_2", "login")]));
        let mut second = record("REC_2", "Mail", "other", "https://mail.example/");
        second["fields"] = json!([{ "label": "password", "type": "password", "value": ["other"] }]);
        second["custom"] = json!([]);
        mock.push_ok(serde_json::to_vec(&json!([record("REC_1", "GitHub", PASSWORD, "https://github.com/login"), second])).unwrap());
        let batch = adapter.pull(&pull_req(&config_b64())).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.items.len(), 2);
        let item = &batch.items[0];
        assert_eq!((item.external_id.as_str(), item.label.as_str(), item.username.as_str(), item.password.as_str()), ("REC_1", "GitHub", "alice@example.com", PASSWORD));
        assert_eq!(item.urls, vec!["https://github.com/login".to_owned(), "https://gist.github.com/".to_owned(), "androidapp://com.example.app".to_owned()]);
        assert_eq!(item.totp_uri.as_deref(), Some("otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!((item.notes.as_deref(), item.vault.as_deref(), item.external_updated_at), (Some("a note"), None, None));
        assert_eq!(item.external_hash, item_hash(SALT, item), "content-hash revision");
        assert_eq!(item.kind, pill_proto::vault::SecretKind::Password);
        let runs = mock.runs();
        assert_eq!(runs[0].args, vec!["--no-cache", "secret", "list", "--json"]);
        assert_eq!(runs[1].args, vec!["--no-cache", "secret", "get", "--uid=REC_1", "--uid=REC_2", "--json"], "the card is never read");
        assert_eq!(runs.len(), 2);
        assert_clean(&mock);
    }

    #[tokio::test]
    async fn a_pull_reads_in_batches_and_a_record_gone_since_is_left_out() {
        let (mock, adapter) = setup();
        let uids: Vec<String> = (0..GET_BATCH + 1).map(|n| format!("REC_{n}")).collect();
        mock.push_ok(list_of(&uids.iter().map(|uid| (uid.as_str(), "login")).collect::<Vec<_>>()));
        // The first batch's answer lacks one record (deleted since): `ksm`
        // answers what it found.
        mock.push_ok(serde_json::to_vec(&uids[1..GET_BATCH].iter().map(|uid| record(uid, uid, PASSWORD, "https://a.example/")).collect::<Vec<_>>()).unwrap());
        // One uid asked for: one object.
        mock.push_ok(serde_json::to_vec(&record(&uids[GET_BATCH], "Last", PASSWORD, "https://a.example/")).unwrap());
        let batch = adapter.pull(&pull_req(&config_b64())).await.unwrap();
        assert_eq!(batch.items.len(), GET_BATCH);
        assert!(batch.complete);
        assert!(!batch.items.iter().any(|item| item.external_id == "REC_0"));
        let runs = mock.runs();
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[1].args.len(), 3 + GET_BATCH + 1);
        assert_eq!(runs[2].args, vec!["--no-cache".to_owned(), "secret".into(), "get".into(), format!("--uid={}", uids[GET_BATCH]), "--json".into()]);
        assert_clean(&mock);
    }

    #[tokio::test]
    async fn a_batch_that_fails_fails_the_pull() {
        let (mock, adapter) = setup();
        mock.push_ok(list_of(&[("REC_1", "login"), ("REC_2", "login")]));
        mock.push(fail(NONE_FOUND));
        assert_eq!(adapter.pull(&pull_req(&config_b64())).await, Err(SyncError::NotFound));
        assert_eq!(mock.runs().len(), 2, "no record-by-record retry");
        // A transient 404 from in front of Keeper is no deletion either.
        mock.push_ok(list_of(&[("REC_1", "login")]));
        mock.push(fail("ksm had a problem: Status Code: 404, Reason: Not Found, Url: https://keepersecurity.com/api/rest/sm/v1/get_secret\n"));
        assert_eq!(adapter.pull(&pull_req(&config_b64())).await, Err(SyncError::Provider("ksm_failed".into())));
        assert_clean(&mock);
    }

    #[tokio::test]
    async fn a_pull_scoped_to_folders_lists_each_and_tags_its_vault() {
        let (mock, adapter) = setup();
        let mut gitlab = record("REC_2", "GitLab", "pw2", "https://gitlab.com/");
        gitlab["custom"] = json!([]);
        let mut github = record("REC_1", "GitHub", PASSWORD, "https://github.com/login");
        github["custom"] = json!([]);
        let mut req = pull_req(&config_b64());
        req.scope = VaultSourceScope { vaults: vec!["FOLDERwork".into(), " FOLDERhome ".into(), "FOLDERwork".into()], ..Default::default() };
        // REC_1 is in both (a shortcut); REC_2 only at home.
        mock.push_ok(list_of(&[("REC_1", "login"), ("REC_x", "sshKeys")]));
        mock.push_ok(list_of(&[("REC_1", "login"), ("REC_2", "login")]));
        mock.push_ok(serde_json::to_vec(&json!([github.clone(), gitlab.clone()])).unwrap());
        let batch = adapter.pull(&req).await.unwrap();
        let got: Vec<(&str, Option<&str>)> = batch.items.iter().map(|i| (i.external_id.as_str(), i.vault.as_deref())).collect();
        assert_eq!(got, vec![("REC_1", Some("FOLDERwork")), ("REC_2", Some("FOLDERhome"))]);
        assert!(batch.complete);
        let runs = mock.runs();
        assert_eq!(runs.len(), 3, "each folder listed once");
        assert_eq!(runs[0].args, vec!["--no-cache", "secret", "list", "--folder=FOLDERwork", "--recursive", "--json"]);
        assert_eq!(runs[1].args, vec!["--no-cache", "secret", "list", "--folder=FOLDERhome", "--recursive", "--json"]);
        assert_eq!(runs[2].args, vec!["--no-cache", "secret", "get", "--uid=REC_1", "--uid=REC_2", "--json"], "each uid read once");
        // Domains narrow a folder scope further.
        req.scope.allow_domains = vec!["gitlab.com".into()];
        mock.push_ok(list_of(&[("REC_1", "login")]));
        mock.push_ok(list_of(&[("REC_2", "login")]));
        mock.push_ok(serde_json::to_vec(&json!([github, gitlab])).unwrap());
        let batch = adapter.pull(&req).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.external_id.as_str()).collect::<Vec<_>>(), vec!["REC_2"]);
        assert_clean(&mock);
        // A folder that is no uid is refused before anything runs.
        let before = mock.runs().len();
        req.scope.vaults = vec!["Work stuff".into()];
        assert_eq!(adapter.pull(&req).await, Err(SyncError::Invalid("ksm_folder_uid".into())));
        req.scope.vaults = vec!["--folder=x;rm".into()];
        assert_eq!(adapter.pull(&req).await, Err(SyncError::Invalid("ksm_folder_uid".into())));
        assert_eq!(mock.runs().len(), before);
    }

    #[tokio::test]
    async fn pull_maps_failures_to_fixed_codes_from_stderr_alone() {
        let (mock, adapter) = setup();
        for (stderr, want) in [
            ("ksm had a problem: Signature is invalid\n", SyncError::BadCredential),
            ("ksm had a problem: Error: access_denied, message=Unable to validate application access\n", SyncError::BadCredential),
            ("Error: invalid_client\n", SyncError::BadCredential),
            ("ksm had a problem: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: certificate has expired\n", SyncError::Provider("ksm_failed".into())),
            ("Error: throttled, message=Due to repeated attempts\n", SyncError::Provider("throttled".into())),
            ("Read timed out.\n", SyncError::TimedOut),
            ("something odd\n", SyncError::Provider("ksm_failed".into())),
        ] {
            mock.push(fail(stderr));
            assert_eq!(adapter.pull(&pull_req(&config_b64())).await.unwrap_err(), want, "{stderr}");
        }
        // What it printed on standard output (it may be a vault) is never read.
        let mut out = CliOutput::new(1, b"Signature is invalid".to_vec());
        out.stderr = Zeroizing::new(b"oops".to_vec());
        mock.push(Ok(out));
        assert_eq!(adapter.pull(&pull_req(&config_b64())).await.unwrap_err(), SyncError::Provider("ksm_failed".into()));
        mock.push(Err(CliError::TimedOut));
        assert_eq!(adapter.pull(&pull_req(&config_b64())).await.unwrap_err(), SyncError::TimedOut);
        mock.push_ok(b"not json".to_vec());
        assert_eq!(adapter.pull(&pull_req(&config_b64())).await.unwrap_err().code(), "provider_error");
        let before = mock.runs().len();
        assert_eq!(adapter.pull(&pull_req("garbage")).await.unwrap_err(), SyncError::BadCredential);
        assert_eq!(mock.runs().len(), before, "a bad credential never runs ksm");
        let missing = KeeperAdapter::with_runner(Arc::new(MockCommandRunner::new()));
        assert_eq!(missing.pull(&pull_req(&config_b64())).await.unwrap_err().code(), "provider_unavailable");
        assert_clean(&mock);
    }

    #[tokio::test]
    async fn jit_fetch_reads_one_record() {
        let (mock, adapter) = setup();
        mock.push_ok(serde_json::to_vec(&record("REC_1", "GitHub", PASSWORD, "https://github.com/login")).unwrap());
        let req = JitFetchRequest { source_id: "vs_k".into(), external_id: "REC_1".into(), vault: None, secrets: secrets(&config_b64()), settings: Default::default() };
        let item = adapter.jit_fetch(&req).await.unwrap();
        assert_eq!(item.password, PASSWORD);
        assert_eq!(mock.runs()[0].args, vec!["--no-cache", "secret", "get", "--uid=REC_1", "--json"]);
        mock.push_ok(b"[]".to_vec());
        assert_eq!(adapter.jit_fetch(&req).await.unwrap_err(), SyncError::NotFound);
        mock.push(fail(NONE_FOUND));
        assert_eq!(adapter.jit_fetch(&req).await.unwrap_err(), SyncError::NotFound);
        mock.push(fail("Cannot find a record for UID REC_1.\n"));
        assert_eq!(adapter.jit_fetch(&req).await.unwrap_err(), SyncError::NotFound);
        mock.push(fail("ksm had a problem: Error: access_denied, message=Unable to validate application access\n"));
        assert_eq!(adapter.jit_fetch(&req).await.unwrap_err(), SyncError::BadCredential);
        let bad = JitFetchRequest { external_id: "--config=x".into(), ..req.clone() };
        assert_eq!(adapter.jit_fetch(&bad).await.unwrap_err().code(), "invalid");
        // A uid that begins with a dash is joined to its flag.
        mock.push_ok(serde_json::to_vec(&record("-dashUid", "D", PASSWORD, "https://d.example/")).unwrap());
        let dash = JitFetchRequest { external_id: "-dashUid".into(), ..req };
        assert!(adapter.jit_fetch(&dash).await.is_ok());
        assert_eq!(mock.runs().last().unwrap().args[3], "--uid=-dashUid");
        assert_clean(&mock);
    }

    #[test]
    fn totp_seeds_become_uris() {
        assert_eq!(normalize_totp("otpauth://totp/X?secret=ABC", "x").as_deref(), Some("otpauth://totp/X?secret=ABC"));
        assert_eq!(normalize_totp("jbsw y3dp ehpk 3pxp", "My Site").as_deref(), Some("otpauth://totp/My%20Site?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(normalize_totp("", "x"), None);
        assert_eq!(normalize_totp("not a seed!", "x"), None);
    }

    #[test]
    fn records_are_read_in_every_shape_ksm_prints() {
        assert_eq!(records_of(WipedJson(json!([{ "uid": "A" }, 3, "x", { "uid": "B" }]))).len(), 2);
        assert_eq!(records_of(WipedJson(json!({ "uid": "A" }))).len(), 1);
        assert_eq!(records_of(WipedJson(json!("text"))).len(), 0);
        let mut card = record("A", "A", "p", "https://a.example/");
        card["type"] = json!("bankCard");
        assert!(item_of(&card, SALT).is_none());
        let bare = json!({ "uid": "B", "title": "Bare", "type": "login", "fields": [{ "type": "password", "value": "single" }] });
        let item = item_of(&bare, SALT).unwrap();
        assert_eq!((item.password.as_str(), item.totp_uri.as_deref(), item.notes.as_deref()), ("single", None, None));
    }
}
