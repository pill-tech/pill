//! Bitwarden and self-hosted Vaultwarden (VS-2C), on the hub, 24/7, two
//! ways:
//!
//! - **Password Manager (`bw`)**: a personal API key (`client_id`,
//!   `client_secret`) and the master password, against Bitwarden's cloud
//!   (US or EU) or a Vaultwarden server (`server_url`). Each call logs in
//!   inside a state folder of its own (`BITWARDENCLI_APPDATA_DIR`, made
//!   `0700` and wiped when the call ends), so two sources never share a
//!   `data.json` and no session is left on disk. The folder starts with the
//!   source's own device id (from its server and client id), so the server
//!   sees one device per source, never a new one each call. Logins are
//!   read and written back as patches.
//! - **Secrets Manager (`bws`)**: a machine account's access token
//!   (`BWS_ACCESS_TOKEN`). Its secrets are read and fetched when used, never
//!   written back: `bws` takes a secret's value only on its argument list,
//!   which a credential never goes on (`SyncError::ReadOnly`).
//!
//! Settings (no secret in them): `mode` (`bw` | `bws`) or `auth`
//! (`api_key` | `secrets_manager`, as the setup form names them), and
//! `server_url` (`https://`, never with credentials in it: neither CLI sends
//! anything over `http://`, to this machine either). The credential is one JSON object:
//! `{"client_id", "client_secret", "master_password"}` for `bw`,
//! `{"access_token"}` (or the bare token) for `bws`. Every secret reaches
//! the CLI in its environment or on its standard input, never its
//! arguments; an item written goes as base64 JSON on standard input.
//!
//! An item's revision is its `revisionDate` and its keyed fingerprint
//! (`<revisionDate>|h1:…`): a write-back applies only while upstream still
//! has the revision it was based on, else upstream's item comes back as a
//! conflict, never written over.
//!
//! A source's write-backs go in one session ([`VaultSyncAdapter::push_batch`]):
//! a login each would soon be more than a Vaultwarden server takes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use pill_proto::vault::{ItemField, SecretKind};
use serde_json::{json, Map, Value};
use zeroize::{Zeroize, Zeroizing};

use super::private_home::PrivateHome;
use crate::cli::{CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

const BW: &str = "bw";
const BWS: &str = "bws";
/// A vault's sync or listing: longer than one call's default.
const LONG: Duration = PUSH_CALL_MOST;
/// A logout, best effort.
const SHORT: Duration = PUSH_CLOSE_MOST;
/// Never inherited from the hub's own environment: another account's
/// session, key or state folder would be used in place of the source's.
/// Nor anything that changes how either prints or reads (`BW_RESPONSE`
/// wraps every answer, `BW_SERVE` ignores standard input) or which config
/// and profile `bws` reads.
const INHERITED: &[&str] = &[
    "BW_SESSION",
    "BW_CLIENTID",
    "BW_CLIENTSECRET",
    "BW_PASSWORD",
    "BW_NOINTERACTION",
    "BW_RESPONSE",
    "BW_QUIET",
    "BW_RAW",
    "BW_PRETTY",
    "BW_CLEANEXIT",
    "BW_SERVE",
    "BITWARDENCLI_APPDATA_DIR",
    "BWS_ACCESS_TOKEN",
    "BWS_SERVER_URL",
    "BWS_CONFIG_FILE",
    "BWS_PROFILE",
];

/// Bitwarden / Vaultwarden's adapter.
#[derive(Clone)]
pub struct BitwardenAdapter {
    runner: Arc<dyn CommandRunner>,
    /// Where each call's own CLI state folder is made (the system's
    /// temporary folder unless a test says).
    appdata_root: PathBuf,
}

impl Default for BitwardenAdapter {
    /// The system's runner, as built by default: the hub's master key is
    /// never inherited by `bw` or `bws` (`cli::PILL_SECRET_ENV`).
    fn default() -> BitwardenAdapter {
        BitwardenAdapter::with_runner(Arc::new(SystemCommandRunner::default()))
    }
}

impl fmt::Debug for BitwardenAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BitwardenAdapter").field("appdata_root", &self.appdata_root).finish_non_exhaustive()
    }
}

impl BitwardenAdapter {
    /// Runs `bw` and `bws` through `runner` (a test's script).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> BitwardenAdapter {
        BitwardenAdapter { runner, appdata_root: std::env::temp_dir() }
    }

    /// Makes each call's state folder under `root`.
    pub fn with_appdata_root(mut self, root: PathBuf) -> BitwardenAdapter {
        self.appdata_root = root;
        self
    }

    /// Logged in and unlocked in a fresh state folder, the vault synced.
    /// The folder starts with the source's own device id in it, so the
    /// server knows each call as the same device, never a new one. No call in
    /// it lasts past `end_by`, its closing aside.
    async fn open_bw(&self, key: &ApiKey, settings: &BTreeMap<String, String>, end_by: Option<Instant>) -> Result<BwSession<'_>, SyncError> {
        let server = server_url(settings)?;
        let appdata = AppData::new(&self.appdata_root, "pill-bw")?;
        let id = device_id(server.as_deref(), &key.client_id);
        let seed = json!({ "global_applicationId_appId": id, "appId": id });
        appdata.write_private("data.json", seed.to_string().as_bytes())?;
        let mut session = BwSession { runner: self.runner.as_ref(), appdata, session: Zeroizing::new(String::new()), logged_in: false, end_by };
        match session.unlock(key, server.as_deref()).await {
            Ok(()) => Ok(session),
            Err(err) => {
                session.close().await;
                Err(err)
            }
        }
    }

    async fn pull_bw(&self, s: &BwSession<'_>, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let listed = s.json(&["list", "items"]).await?;
        // Both looked up, or the pull fails: a vault left unnamed would
        // drop its items from a scope, and a complete pull would read them
        // as deleted.
        let names = Names { folders: s.names(&["list", "folders"]).await?, collections: s.names(&["list", "collections"]).await? };
        let list = listed.as_array().ok_or_else(unreadable)?;
        let items = list.iter().filter_map(|v| bw_item(v, &names, &req.secrets.salt)).filter(|item| scope_takes(&req.scope, item)).collect();
        Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() })
    }

    async fn push_bw(&self, s: &BwSession<'_>, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let salt = &req.secrets.salt;
        if req.item.external_id.trim().is_empty() {
            if req.op == WritebackOp::Delete {
                return Err(SyncError::Invalid("external_id".into()));
            }
            let folder_id = match req.item.vault.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
                Some(name) => s.names(&["list", "folders"]).await?.into_iter().find(|(_, folder)| folder.eq_ignore_ascii_case(name)).map(|(id, _)| id),
                None => None,
            };
            let payload = encoded(&Wiped(new_bw_item(&req.item, folder_id)))?;
            let created = json_of(&s.run_input(&["create", "item"], payload).await?)?;
            let item = bw_item(&created, &Names::default(), salt).ok_or_else(unreadable)?;
            return Ok(applied(&item));
        }
        let id = checked_id(&req.item.external_id)?;
        let mut upstream = match s.get_item(id).await {
            Ok(upstream) => upstream,
            // Already gone: what a delete asked for.
            Err(SyncError::NotFound) if req.op == WritebackOp::Delete => return Ok(PushOutcome::Applied { external_id: id.to_owned(), new_hash: String::new(), updated_at: None }),
            Err(err) => return Err(err),
        };
        let current = bw_item(&upstream, &Names::default(), salt).ok_or_else(|| SyncError::Invalid("not_a_login".into()))?;
        if req.base_revision.as_deref() != Some(current.external_hash.as_str()) {
            return Ok(PushOutcome::Conflict { upstream: current });
        }
        if req.op == WritebackOp::Delete {
            // To the trash, where the owner can still restore it.
            s.run(&["delete", "item", id]).await?;
            return Ok(PushOutcome::Applied { external_id: id.to_owned(), new_hash: String::new(), updated_at: None });
        }
        patch_bw(&mut upstream, &req.item, &req.changed, req.urls_had())?;
        let out = s.run_input(&["edit", "item", id], encoded(&upstream)?).await?;
        let edited = match json_of(&out) {
            Ok(edited) => edited,
            Err(_) => s.get_item(id).await?,
        };
        let item = bw_item(&edited, &Names::default(), salt).ok_or_else(unreadable)?;
        Ok(applied(&item))
    }

    async fn pull_bws(&self, token: &Zeroizing<String>, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let server = server_url(&req.settings)?;
        let runner = self.runner.as_ref();
        let config = BwsConfig::new(&self.appdata_root)?;
        let listed = json_of(&ran(runner, config.spec(token, server.as_deref(), &["secret", "list"]), bws_failure).await?)?;
        let projects = json_of(&ran(runner, config.spec(token, server.as_deref(), &["project", "list"]), bws_failure).await?)?;
        let projects = names_of(&projects);
        let list = listed.as_array().ok_or_else(unreadable)?;
        let items = list.iter().filter_map(|v| bws_item(v, &projects, &req.secrets.salt)).filter(|item| scope_takes(&req.scope, item)).collect();
        Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() })
    }

    async fn fetch_bws(&self, token: &Zeroizing<String>, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let server = server_url(&req.settings)?;
        let id = checked_id(&req.external_id)?;
        let config = BwsConfig::new(&self.appdata_root)?;
        let got = json_of(&ran(self.runner.as_ref(), config.spec(token, server.as_deref(), &["secret", "get", id]), bws_failure).await?)?;
        let item = bws_item(&got, &BTreeMap::new(), &req.secrets.salt).filter(|item| item.external_id == id).ok_or(SyncError::NotFound)?;
        Ok(Zeroizing::new(item))
    }
}

#[async_trait]
impl VaultSyncAdapter for BitwardenAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::Bitwarden
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: true, supports_jit: true, supports_hub_cloud: true, supports_machine_local: false, default_locality: SyncLocality::Hub }
    }

    /// Secrets Manager (`bws`) takes a value only on its arguments, so it is
    /// read alone (VS-1R3 N2): a source set to it never writes back.
    fn writes_back(&self, settings: &BTreeMap<String, String>) -> bool {
        !matches!(mode_setting(settings), Ok(Some(Mode::Bws)) | Err(_))
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        let (bw, bws) = (self.runner.which(BW).is_some(), self.runner.which(BWS).is_some());
        let (state, detail, writeback) = match (mode_setting(&ctx.settings), server_url(&ctx.settings)) {
            (Err(_), _) => (ProbeState::Unavailable, "invalid_settings", true),
            (_, Err(_)) => (ProbeState::Unavailable, "invalid_server_url", true),
            (Ok(Some(Mode::Bws)), _) if bws => (ProbeState::Ready, "bws", false),
            (Ok(Some(Mode::Bws)), _) => (ProbeState::Missing, "bws_cli_missing", false),
            (Ok(Some(Mode::Bw)), _) if bw => (ProbeState::Ready, "bw", true),
            (Ok(Some(Mode::Bw)), _) => (ProbeState::Missing, "bw_cli_missing", true),
            (Ok(None), _) => match (bw, bws) {
                (true, true) => (ProbeState::Ready, "bw · bws", true),
                (true, false) => (ProbeState::Ready, "bw", true),
                // Only Secrets Manager can run here, and it never writes back.
                (false, true) => (ProbeState::Ready, "bws", false),
                (false, false) => (ProbeState::Missing, "bw_cli_missing", true),
            },
        };
        ProviderProbe { provider: self.provider(), state, detail: Some(detail.to_owned()), supports_writeback: writeback, node: None }
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        match credential_of(&req.secrets, &req.settings)? {
            Credential::ApiKey(key) => {
                let session = self.open_bw(&key, &req.settings, None).await?;
                let pulled = self.pull_bw(&session, req).await;
                session.close().await;
                pulled
            }
            Credential::AccessToken(token) => self.pull_bws(&token, req).await,
        }
    }

    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        match credential_of(&req.secrets, &req.settings)? {
            Credential::ApiKey(key) => {
                let session = self.open_bw(&key, &req.settings, None).await?;
                let pushed = self.push_bw(&session, req).await;
                session.close().await;
                pushed
            }
            // `bws secret create|edit` take the value on their argument list.
            Credential::AccessToken(_) => Err(SyncError::ReadOnly),
        }
    }

    async fn push_batch(&self, reqs: &[PushRequest], answers: &PushAnswers) -> Result<(), SyncError> {
        let Some(first) = reqs.first() else { return Ok(()) };
        // One session is one account's: never another's items in it.
        if reqs.iter().any(|req| req.settings != first.settings || req.secrets.credential.as_deref() != first.secrets.credential.as_deref()) {
            push_each(self, reqs, answers).await;
            return Ok(());
        }
        let key = match credential_of(&first.secrets, &first.settings)? {
            Credential::ApiKey(key) => key,
            Credential::AccessToken(_) => {
                for _ in reqs {
                    answers.tell(Err(SyncError::ReadOnly));
                }
                return Ok(());
            }
        };
        let session = self.open_bw(&key, &first.settings, answers.end_by()).await?;
        for req in reqs {
            if !answers.tell(self.push_bw(&session, req).await) {
                break;
            }
        }
        session.close().await;
        Ok(())
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        match credential_of(&req.secrets, &req.settings)? {
            Credential::ApiKey(key) => {
                let id = checked_id(&req.external_id)?;
                let session = self.open_bw(&key, &req.settings, None).await?;
                let fetched = match session.get_item(id).await {
                    Ok(got) => bw_item(&got, &Names::default(), &req.secrets.salt).map(Zeroizing::new).ok_or(SyncError::NotFound),
                    Err(err) => Err(err),
                };
                session.close().await;
                fetched
            }
            Credential::AccessToken(token) => self.fetch_bws(&token, req).await,
        }
    }
}

// ---------------------------------------------------------------------------
// Settings and credential
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Bw,
    Bws,
}

fn mode_named(value: &str) -> Option<Mode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "bw" | "api_key" | "apikey" | "password_manager" => Some(Mode::Bw),
        "bws" | "secrets_manager" | "access_token" => Some(Mode::Bws),
        _ => None,
    }
}

/// The mode the settings name, by `mode` or `auth` (both only if they
/// agree); none when neither is set.
fn mode_setting(settings: &BTreeMap<String, String>) -> Result<Option<Mode>, SyncError> {
    let mut found = None;
    for key in ["mode", "auth"] {
        let Some(value) = settings.get(key).map(|value| value.trim()).filter(|value| !value.is_empty()) else { continue };
        let mode = mode_named(value).ok_or_else(|| SyncError::Invalid(format!("{key}: bw or bws")))?;
        if found.is_some_and(|found| found != mode) {
            return Err(SyncError::Invalid("mode and auth disagree".into()));
        }
        found = Some(mode);
    }
    Ok(found)
}

/// The vault server, if one is named: `https://` with no credentials,
/// query or fragment in it. Neither CLI as released sends a request over
/// `http://`, not even to this machine (`bw` 2026.11 answers `Insecure URL not
/// allowed`; `bws` is built `https_only`), so such an address is refused
/// here, told what it needs.
fn server_url(settings: &BTreeMap<String, String>) -> Result<Option<String>, SyncError> {
    let Some(raw) = settings.get("server_url").map(|value| value.trim()).filter(|value| !value.is_empty()) else { return Ok(None) };
    let bad = || SyncError::Invalid("server_url: an https:// address".into());
    if raw.len() > 2048 || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad());
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") {
        return Err(https_required());
    }
    let rest = lower.strip_prefix("https://").ok_or_else(bad)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || rest.contains(['?', '#']) {
        return Err(bad());
    }
    Ok(Some(raw.trim_end_matches('/').to_owned()))
}

fn https_required() -> SyncError {
    SyncError::Invalid("server_url_https_required".into())
}

struct ApiKey {
    client_id: Zeroizing<String>,
    client_secret: Zeroizing<String>,
    master_password: Zeroizing<String>,
}

enum Credential {
    ApiKey(ApiKey),
    AccessToken(Zeroizing<String>),
}

/// The credential's JSON as read: every value wiped when it goes.
#[derive(Default, serde::Deserialize)]
struct CredentialIn {
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    client_secret: Option<String>,
    #[serde(default, alias = "password")]
    master_password: Option<String>,
    #[serde(default, alias = "token")]
    access_token: Option<String>,
}

impl Drop for CredentialIn {
    fn drop(&mut self) {
        for value in [&mut self.client_id, &mut self.client_secret, &mut self.master_password, &mut self.access_token].into_iter().flatten() {
            value.zeroize();
        }
    }
}

/// `value`, trimmed or whole, its original wiped.
fn secret(value: Option<String>, trim: bool) -> Zeroizing<String> {
    let mut value = value.unwrap_or_default();
    let kept = Zeroizing::new(if trim { value.trim().to_owned() } else { value.clone() });
    value.zeroize();
    kept
}

/// The source's credential: an API key and master password (`bw`) or an
/// access token (`bws`), by the settings' mode or, with none set, by what
/// the credential holds.
fn credential_of(secrets: &SourceSecrets, settings: &BTreeMap<String, String>) -> Result<Credential, SyncError> {
    let mode = mode_setting(settings)?;
    let raw = secrets.credential.as_ref().map(|credential| credential.trim()).filter(|credential| !credential.is_empty()).ok_or_else(|| SyncError::Invalid("credential_missing".into()))?;
    if !raw.starts_with('{') {
        // A bare string is a machine account's token.
        return match mode {
            Some(Mode::Bw) => Err(SyncError::Invalid("credential_unreadable".into())),
            _ => Ok(Credential::AccessToken(Zeroizing::new(raw.to_owned()))),
        };
    }
    let mut given: CredentialIn = serde_json::from_str(raw).map_err(|_| SyncError::Invalid("credential_unreadable".into()))?;
    let has_key = given.client_id.as_deref().is_some_and(|id| !id.trim().is_empty());
    match mode.unwrap_or(if has_key || given.access_token.is_none() { Mode::Bw } else { Mode::Bws }) {
        Mode::Bw => {
            let key = ApiKey { client_id: secret(given.client_id.take(), true), client_secret: secret(given.client_secret.take(), true), master_password: secret(given.master_password.take(), false) };
            if key.client_id.is_empty() || key.client_secret.is_empty() || key.master_password.is_empty() {
                return Err(SyncError::Invalid("credential_incomplete".into()));
            }
            Ok(Credential::ApiKey(key))
        }
        Mode::Bws => {
            let token = secret(given.access_token.take(), true);
            if token.is_empty() {
                return Err(SyncError::Invalid("credential_incomplete".into()));
            }
            Ok(Credential::AccessToken(token))
        }
    }
}

/// An item's id as it goes on an argument list: a Bitwarden id (a UUID),
/// never a flag or a search.
fn checked_id(id: &str) -> Result<&str, SyncError> {
    let id = id.trim();
    let ok = (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && id.as_bytes()[0].is_ascii_alphanumeric();
    if ok {
        Ok(id)
    } else {
        Err(SyncError::Invalid("external_id".into()))
    }
}

// ---------------------------------------------------------------------------
// Running the CLIs
// ---------------------------------------------------------------------------

/// One call's own state folder (`bw`'s `BITWARDENCLI_APPDATA_DIR`, `bws`'s
/// config and state), `0700`, removed when it goes.
struct AppData {
    home: PrivateHome,
}

impl AppData {
    fn new(root: &Path, prefix: &str) -> Result<AppData, SyncError> {
        PrivateHome::new(root, prefix).map(|home| AppData { home }).map_err(|_| SyncError::Provider("appdata_unavailable".into()))
    }

    fn env(&self) -> Zeroizing<String> {
        Zeroizing::new(self.home.path.to_string_lossy().into_owned())
    }

    /// `name` in the folder, new, `0600`, holding `bytes`.
    fn write_private(&self, name: &str, bytes: &[u8]) -> Result<PathBuf, SyncError> {
        use std::io::Write as _;
        let path = self.home.path.join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options.open(&path).and_then(|mut file| file.write_all(bytes));
        written.map(|()| path).map_err(|_| SyncError::Provider("appdata_unavailable".into()))
    }
}

/// The source's `bw` device id: a UUID (v4 in form) from the server and
/// the API key's client id alone, the same on every call, so the server
/// sees one device per source, never a new one (and no new-device email)
/// each sync. Never from the client secret or the master password.
fn device_id(server: Option<&str>, client_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in ["pill.vault_sync.bw.app_id", server.unwrap_or_default(), client_id.trim()] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// `bw <args> --nointeraction` in `appdata`, nothing of the hub's own
/// Bitwarden environment inherited.
fn bw_spec(appdata: &AppData, args: &[&str]) -> CliSpec {
    let mut spec = CliSpec::new(BW, args.iter().copied().chain(["--nointeraction"]));
    for key in INHERITED.iter().copied() {
        spec = spec.env_remove(key);
    }
    spec.env("BITWARDENCLI_APPDATA_DIR", appdata.env()).env("BW_NOINTERACTION", Zeroizing::new("true".into()))
}

/// One call's own `bws` config (`BWS_CONFIG_FILE`): no state kept
/// (`state_opt_out`), and any it keeps anyway in the call's own folder, so
/// `bws` never reads or writes the hub's `~/.config/bws`.
struct BwsConfig {
    /// Held for the call, removed when it goes.
    _folder: AppData,
    file: PathBuf,
}

impl BwsConfig {
    fn new(root: &Path) -> Result<BwsConfig, SyncError> {
        let folder = AppData::new(root, "pill-bws")?;
        let state = folder.home.path.join("state");
        // A string: every `bws` reads one (older ones took no bool).
        let text = format!("[profiles.default]\nstate_opt_out = \"true\"\nstate_dir = {}\n", toml_string(&state.to_string_lossy()));
        let file = folder.write_private("config", text.as_bytes())?;
        Ok(BwsConfig { _folder: folder, file })
    }

    /// `bws --output json --color no <args>` with the token (and the
    /// server) in its environment.
    fn spec(&self, token: &Zeroizing<String>, server: Option<&str>, args: &[&str]) -> CliSpec {
        let mut spec = CliSpec::new(BWS, ["--output", "json", "--color", "no"].into_iter().chain(args.iter().copied()));
        for key in INHERITED.iter().copied() {
            spec = spec.env_remove(key);
        }
        spec = spec.env("BWS_ACCESS_TOKEN", token.clone()).env("BWS_CONFIG_FILE", Zeroizing::new(self.file.to_string_lossy().into_owned()));
        if let Some(server) = server {
            spec = spec.env("BWS_SERVER_URL", Zeroizing::new(server.to_owned()));
        }
        spec.timeout(LONG)
    }
}

/// `text` as a TOML basic string.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Runs `spec`; one that exits non-zero is `failed`'s reading of it.
async fn ran(runner: &dyn CommandRunner, spec: CliSpec, failed: fn(&CliOutput) -> SyncError) -> Result<CliOutput, SyncError> {
    let out = runner.run(&spec).await?;
    if out.success() {
        Ok(out)
    } else {
        Err(failed(&out))
    }
}

/// What a run said, lower case, to read its failure by (wiped when it goes).
fn said(out: &CliOutput) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(2 * (out.stderr.len() + out.stdout.len()) + 1));
    for bytes in [&out.stderr[..], &out.stdout[..]] {
        for c in String::from_utf8_lossy(bytes).chars() {
            text.extend(c.to_lowercase());
        }
        text.push('\n');
    }
    text
}

const UNREACHABLE: [&str; 7] = ["fetch failed", "econnrefused", "enotfound", "getaddrinfo", "etimedout", "certificate", "network error"];

/// What `bw` prints of a proxy that answers for a server that does not
/// (`ErrorResponse { response: null, statusCode: 502 }`).
const PROXY_ANSWERED: [&str; 3] = ["statuscode: 502", "statuscode: 503", "statuscode: 504"];

/// What `bw` 2026.11 says of a wrong master password, and of an item that
/// does not decrypt.
const UNDECRYPTED: [&str; 2] = ["cryptography error", "decryption operation failed"];

/// A failed `bw` run as a fixed error: never its words.
fn bw_failure(out: &CliOutput) -> SyncError {
    let text = said(out);
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    // First: a server that takes no more logins for now may say so beside
    // `invalid_grant`, and its credential is not to blame.
    if has(&["too many login requests", "too many requests", "rate limit", "statuscode: 429"]) {
        SyncError::Provider(RATE_LIMITED.into())
    } else if has(&["insecure url not allowed"]) {
        https_required()
    } else if has(&[
        "client_id or client_secret",
        "incorrect client_secret",
        // An account there is none of, an id that is none, and an
        // organization's key, which `bw` cannot log in with.
        "invalid client_id",
        "invalid api key",
        "invalid_client",
        "invalid master password",
        "master password is incorrect",
        "username or password is incorrect",
        "invalid_grant",
    ]) || has(&UNDECRYPTED)
    {
        SyncError::BadCredential
    } else if has(&["vault is locked", "not logged in", "session key is invalid"]) {
        SyncError::Locked
    } else if has(&PROXY_ANSWERED) {
        // Before `not found`, which the proxy's own page may say.
        SyncError::Provider(SERVER_UNREACHABLE.into())
    } else if has(&["not found"]) {
        SyncError::NotFound
    } else if has(&UNREACHABLE[..]) {
        SyncError::Provider(SERVER_UNREACHABLE.into())
    } else {
        SyncError::Provider("bw_failed".into())
    }
}

/// A failed run in an unlocked session: its master password was the right one,
/// so an item that does not decrypt is that item's own trouble.
fn bw_unlocked_failure(out: &CliOutput) -> SyncError {
    let text = said(out);
    match bw_failure(out) {
        SyncError::BadCredential if UNDECRYPTED.iter().any(|needle| text.contains(needle)) => SyncError::Provider("bw_failed".into()),
        err => err,
    }
}

/// A failed `bws` run as a fixed error: never its words.
fn bws_failure(out: &CliOutput) -> SyncError {
    let text = said(out);
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if has(&["access token", "unauthorized", "invalid_client", "forbidden"]) {
        SyncError::BadCredential
    } else if has(&["not found"]) {
        SyncError::NotFound
    } else if has(&UNREACHABLE[..]) {
        SyncError::Provider(SERVER_UNREACHABLE.into())
    } else {
        SyncError::Provider("bws_failed".into())
    }
}

/// A logged-in `bw`, its state folder removed when it goes.
struct BwSession<'a> {
    runner: &'a dyn CommandRunner,
    appdata: AppData,
    /// `BW_SESSION`: in each run's environment, never its arguments.
    session: Zeroizing<String>,
    /// There is a login to end.
    logged_in: bool,
    /// When its calls end, whether or not they are done.
    end_by: Option<Instant>,
}

impl BwSession<'_> {
    /// The server set, logged in with the API key, unlocked with the master
    /// password, synced.
    async fn unlock(&mut self, key: &ApiKey, server: Option<&str>) -> Result<(), SyncError> {
        if let Some(server) = server {
            ran(self.runner, bw_spec(&self.appdata, &["config", "server", server]), bw_failure).await?;
        }
        let login = bw_spec(&self.appdata, &["login", "--apikey"]).env("BW_CLIENTID", key.client_id.clone()).env("BW_CLIENTSECRET", key.client_secret.clone());
        ran(self.runner, login, bw_failure).await?;
        self.logged_in = true;
        let unlock = bw_spec(&self.appdata, &["unlock", "--passwordenv", "BW_PASSWORD", "--raw"]).env("BW_PASSWORD", key.master_password.clone());
        let out = ran(self.runner, unlock, bw_failure).await?;
        let session = std::str::from_utf8(&out.stdout).map(str::trim).unwrap_or_default();
        if session.is_empty() || session.chars().any(char::is_whitespace) {
            return Err(SyncError::Locked);
        }
        self.session = Zeroizing::new(session.to_owned());
        self.run(&["sync"]).await.map(drop)
    }

    fn spec(&self, args: &[&str]) -> CliSpec {
        let left = self.end_by.map_or(LONG, |by| by.saturating_duration_since(Instant::now()));
        bw_spec(&self.appdata, args).env("BW_SESSION", self.session.clone()).timeout(left.min(LONG))
    }

    async fn run(&self, args: &[&str]) -> Result<CliOutput, SyncError> {
        ran(self.runner, self.spec(args), bw_unlocked_failure).await
    }

    /// With `input` on its standard input.
    async fn run_input(&self, args: &[&str], input: Zeroizing<Vec<u8>>) -> Result<CliOutput, SyncError> {
        ran(self.runner, self.spec(args).stdin(input), bw_unlocked_failure).await
    }

    async fn json(&self, args: &[&str]) -> Result<Wiped, SyncError> {
        json_of(&self.run(args).await?)
    }

    /// `bw get item <id>`: that item exactly, never one a search found.
    async fn get_item(&self, id: &str) -> Result<Wiped, SyncError> {
        let got = self.json(&["get", "item", id]).await?;
        // In the trash is gone: never a conflict to settle, never a value.
        if str_at(&got, "id") != id || in_trash(&got) {
            return Err(SyncError::NotFound);
        }
        Ok(got)
    }

    /// Folders' (or collections') names by id.
    async fn names(&self, args: &[&str]) -> Result<BTreeMap<String, String>, SyncError> {
        let listed = self.json(args).await?;
        Ok(names_of(&listed))
    }

    /// Logged out where it logged in, best effort; the state folder removed
    /// whatever it says.
    async fn close(self) {
        if !self.logged_in {
            return;
        }
        let _ = self.runner.run(&bw_spec(&self.appdata, &["logout"]).timeout(SHORT)).await;
    }
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

/// JSON a CLI printed or is sent, every string in it wiped when it goes.
struct Wiped(Value);

impl std::ops::Deref for Wiped {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.0
    }
}

impl std::ops::DerefMut for Wiped {
    fn deref_mut(&mut self) -> &mut Value {
        &mut self.0
    }
}

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        Value::Object(fields) => fields.values_mut().for_each(wipe),
        _ => {}
    }
}

fn unreadable() -> SyncError {
    SyncError::Provider("unreadable_output".into())
}

fn json_of(out: &CliOutput) -> Result<Wiped, SyncError> {
    serde_json::from_slice(&out.stdout).map(Wiped).map_err(|_| unreadable())
}

/// Base64 of `value`'s JSON, as `bw create|edit item` read it on standard
/// input.
fn encoded(value: &Value) -> Result<Zeroizing<Vec<u8>>, SyncError> {
    let json = Zeroizing::new(serde_json::to_vec(value).map_err(|_| SyncError::Provider("unencodable".into()))?);
    Ok(Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&json[..]).into_bytes()))
}

fn str_at<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Ids to names from a listing (`[{"id", "name"}]`).
fn names_of(list: &Value) -> BTreeMap<String, String> {
    list.as_array()
        .map(|list| list.iter().filter(|entry| !str_at(entry, "id").is_empty() && !str_at(entry, "name").is_empty()).map(|entry| (str_at(entry, "id").to_owned(), str_at(entry, "name").to_owned())).collect())
        .unwrap_or_default()
}

/// Folder and collection names, by id.
#[derive(Default)]
struct Names {
    folders: BTreeMap<String, String>,
    collections: BTreeMap<String, String>,
}

/// An item's revision: upstream's `revisionDate` and its keyed fingerprint.
fn revision_of(revision_date: &str, salt: &[u8], item: &ExternalItem) -> String {
    let hash = item_hash(salt, item);
    let date = revision_date.trim();
    if date.is_empty() || date.len() > 64 || !date.bytes().all(|b| b.is_ascii_graphic()) {
        hash
    } else {
        format!("{date}|{hash}")
    }
}

fn applied(item: &ExternalItem) -> PushOutcome {
    PushOutcome::Applied { external_id: item.external_id.clone(), new_hash: item.external_hash.clone(), updated_at: item.external_updated_at }
}

/// Whether an item is in the trash (`deletedDate` set).
fn in_trash(v: &Value) -> bool {
    v.get("deletedDate").is_some_and(|date| !date.is_null())
}

/// A `bw` login (`type` 1) as an item; none for any other kind, or one in
/// the trash.
fn bw_item(v: &Value, names: &Names, salt: &[u8]) -> Option<ExternalItem> {
    if v.get("type").and_then(Value::as_u64) != Some(1) || in_trash(v) {
        return None;
    }
    let id = str_at(v, "id").trim();
    if id.is_empty() {
        return None;
    }
    let label = str_at(v, "name").trim();
    let login = v.get("login").filter(|login| login.is_object());
    let of_login = |key: &str| login.map(|login| str_at(login, key)).unwrap_or_default();
    let urls = login.and_then(|login| login.get("uris")).and_then(Value::as_array).map(|uris| uris.iter().map(|uri| str_at(uri, "uri").trim()).filter(|uri| !uri.is_empty()).map(str::to_owned).collect()).unwrap_or_default();
    let vault = names.folders.get(str_at(v, "folderId")).cloned().or_else(|| v.get("collectionIds").and_then(Value::as_array).and_then(|ids| ids.iter().filter_map(Value::as_str).find_map(|id| names.collections.get(id).cloned())));
    let revision_date = str_at(v, "revisionDate");
    let mut item = ExternalItem::new(id, label).with(|i| {
        i.kind = SecretKind::Password;
        i.vault = vault;
        i.username = of_login("username").to_owned();
        i.password = of_login("password").to_owned();
        i.urls = urls;
        i.totp_uri = totp_uri_of(of_login("totp"));
        i.notes = Some(str_at(v, "notes")).filter(|notes| !notes.is_empty()).map(str::to_owned);
        i.external_updated_at = millis_of(revision_date);
    });
    item.external_hash = revision_of(revision_date, salt, &item);
    Some(item)
}

/// A `bws` secret as an item: its key the label, its value the password,
/// its project the vault.
fn bws_item(v: &Value, projects: &BTreeMap<String, String>, salt: &[u8]) -> Option<ExternalItem> {
    let id = str_at(v, "id").trim();
    if id.is_empty() {
        return None;
    }
    let project = str_at(v, "projectId");
    let revision_date = str_at(v, "revisionDate");
    let mut item = ExternalItem::new(id, str_at(v, "key").trim()).with(|i| {
        i.kind = SecretKind::Password;
        i.vault = projects.get(project).cloned().or_else(|| Some(project.to_owned()).filter(|project| !project.is_empty()));
        i.password = str_at(v, "value").to_owned();
        i.notes = Some(str_at(v, "note")).filter(|note| !note.is_empty()).map(str::to_owned);
        i.external_updated_at = millis_of(revision_date);
    });
    item.external_hash = revision_of(revision_date, salt, &item);
    Some(item)
}

/// Sets `key`, the old value wiped first.
fn set(fields: &mut Map<String, Value>, key: &str, value: Value) {
    if let Some(old) = fields.get_mut(key) {
        wipe(old);
    }
    fields.insert(key.to_owned(), value);
}

fn text_or_null(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        Value::String(text.to_owned())
    }
}

/// `urls` (as Pill keeps them: normalized, at most [`URLS_MOST`]) as
/// `login.uris`. Every uri upstream has is kept as it is, its `match` rule
/// and all, while Pill still holds its normalized form; one Pill had and
/// dropped goes. Every uri Pill never had stays whatever Pill sent
/// ([`UrlsHad::among`]): an app's link (no web address), one longer than
/// [`URL_BYTES_MOST`], one past the first [`URLS_MOST`] a pull carries. A url
/// Pill added goes in new, after them; past what a pull carries, it changes
/// places with one Pill does not hold ([`url_to_move_up`]).
fn merged_uris(old: Option<&Value>, urls: &[String], had: UrlsHad<'_>) -> Value {
    let old: &[Value] = old.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let normal = |url: &str| normalize_url(url.trim()).unwrap_or_else(|| url.trim().to_owned());
    let held: BTreeSet<String> = urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty()).map(normal).collect();
    let there: Vec<&str> = old.iter().map(|uri| str_at(uri, "uri").trim()).collect();
    let mut out: Vec<Value> = Vec::new();
    let mut kept_forms: BTreeSet<String> = BTreeSet::new();
    for ((uri, text), had) in old.iter().zip(&there).zip(had.among(&there)) {
        if had.is_some_and(|form| !held.contains(&form)) {
            continue;
        }
        // One too long to be carried stands for none Pill holds.
        if url_fits(text) {
            kept_forms.extend(normalize_url(text));
        }
        out.push(uri.clone());
    }
    for url in urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty()) {
        if kept_forms.insert(normal(url)) {
            out.push(json!({ "match": null, "uri": url }));
        }
    }
    loop {
        let there: Vec<&str> = out.iter().map(|uri| str_at(uri, "uri").trim()).collect();
        let Some((past, spare)) = url_to_move_up(&there, &held, None) else { break };
        out.swap(past, spare);
    }
    Value::Array(out)
}

/// Upstream's item with the `changed` fields alone taken from `item`;
/// everything else it holds (custom fields, passkeys, password history,
/// collections, favourite, reprompt) as it was.
fn patch_bw(upstream: &mut Value, item: &ExternalItem, changed: &BTreeSet<ItemField>, had: UrlsHad<'_>) -> Result<(), SyncError> {
    let fields = upstream.as_object_mut().ok_or_else(unreadable)?;
    for field in changed {
        match field {
            ItemField::Label => set(fields, "name", Value::String(item.label.trim().to_owned())),
            ItemField::Notes => set(fields, "notes", text_or_null(item.notes.as_deref().unwrap_or_default())),
            _ => {}
        }
    }
    if !fields.get("login").is_some_and(Value::is_object) {
        set(fields, "login", json!({}));
    }
    let Some(login) = fields.get_mut("login").and_then(Value::as_object_mut) else { return Err(unreadable()) };
    for field in changed {
        match field {
            ItemField::Username => set(login, "username", text_or_null(&item.username)),
            ItemField::Password => set(login, "password", text_or_null(&item.password)),
            ItemField::TotpUri => set(login, "totp", text_or_null(item.totp_uri.as_deref().unwrap_or_default().trim())),
            ItemField::Urls => {
                let uris = merged_uris(login.get("uris"), &item.urls, had);
                set(login, "uris", uris);
            }
            ItemField::Label | ItemField::Notes | ItemField::Unknown => {}
        }
    }
    Ok(())
}

/// A new login, whole, as `bw create item` takes it.
fn new_bw_item(item: &ExternalItem, folder_id: Option<String>) -> Value {
    let uris: Vec<Value> = item.urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty()).map(|url| json!({ "match": null, "uri": url })).collect();
    json!({
        "organizationId": null,
        "collectionIds": null,
        "folderId": folder_id,
        "type": 1,
        "name": item.label.trim(),
        "notes": text_or_null(item.notes.as_deref().unwrap_or_default()),
        "favorite": false,
        "fields": [],
        "login": {
            "uris": uris,
            "username": text_or_null(&item.username),
            "password": text_or_null(&item.password),
            "totp": text_or_null(item.totp_uri.as_deref().unwrap_or_default().trim()),
        },
        "secureNote": null,
        "card": null,
        "identity": null,
        "reprompt": 0,
    })
}

/// The account name a URI made from a bare TOTP key is given: fixed, so a
/// rename (in Pill or upstream) never reads as a change of the key.
const TOTP_ACCOUNT: &str = "account";

/// A login's TOTP as a URI: an `otpauth://` (or `steam://`) one as it is, a
/// bare base32 key made one under [`TOTP_ACCOUNT`]; anything else as it is
/// (the hub leaves out a key it cannot read).
fn totp_uri_of(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let scheme = |prefix: &str| raw.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix));
    if scheme("otpauth://") || scheme("steam://") {
        return Some(raw.to_owned());
    }
    let mut seed = Zeroizing::new(String::with_capacity(raw.len()));
    for c in raw.chars().filter(|c| !matches!(c, ' ' | '-' | '=')) {
        seed.push(c.to_ascii_uppercase());
    }
    if seed.is_empty() || !seed.chars().all(|c| matches!(c, 'A'..='Z' | '2'..='7')) {
        return Some(raw.to_owned());
    }
    Some(format!("otpauth://totp/{TOTP_ACCOUNT}?secret={}", seed.as_str()))
}

/// An RFC 3339 time (`2026-12-01T10:00:00.123Z`, `…+01:00`) in
/// milliseconds since the epoch.
fn millis_of(text: &str) -> Option<pill_proto::Millis> {
    let text = text.trim();
    let b = text.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |from: usize, to: usize| text.get(from..to).filter(|part| part.bytes().all(|b| b.is_ascii_digit())).and_then(|part| part.parse::<i64>().ok());
    let (year, month, day, hour, minute, second) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = &text[19..];
    let mut millis = 0i64;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        for (at, d) in fraction.bytes().take(3).enumerate().filter(|(at, _)| *at < digits) {
            millis += i64::from(d - b'0') * [100, 10, 1][at];
        }
        rest = &fraction[digits..];
    }
    let offset_minutes = match rest {
        "" | "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let zone = &rest[1..];
            let (h, m) = zone.split_once(':').unwrap_or((zone.get(..2)?, zone.get(2..)?));
            if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
                return None;
            }
            sign * (h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
        }
    };
    let days = days_from_civil(year, month, day);
    Some(((days * 86_400 + hour * 3_600 + minute * 60 + second - offset_minutes * 60) * 1_000) + millis)
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{CliError, MockCommandRunner};

    const CLIENT_ID: &str = "user.5a1b2c3d-client-id";
    const CLIENT_SECRET: &str = "cs-very-secret-value-1";
    const MASTER: &str = " master pass phrase 1 ";
    const SESSION: &str = "c2Vzc2lvbi1rZXktdmFsdWUtMQ==";
    const ITEM_PW: &str = "item-password-hunter2";
    const NEW_PW: &str = "new-password-tr0ub4dor";
    const TOKEN: &str = "0.48b4774c-bws-access-token-value";
    const SALT: &[u8] = b"source-salt";

    fn root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-bw-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Every call's state folder is gone once it ends.
    fn assert_wiped(root: &Path) {
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 0, "a state folder left behind");
        let _ = std::fs::remove_dir_all(root);
    }

    fn adapter(mock: &Arc<MockCommandRunner>, root: &Path) -> BitwardenAdapter {
        BitwardenAdapter::with_runner(mock.clone()).with_appdata_root(root.to_path_buf())
    }

    fn api_key() -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: Some(Zeroizing::new(json!({ "client_id": CLIENT_ID, "client_secret": CLIENT_SECRET, "master_password": MASTER }).to_string())) }
    }

    fn token(credential: String) -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: Some(Zeroizing::new(credential)) }
    }

    fn settings(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn failed(stderr: &str) -> Result<CliOutput, CliError> {
        Ok(CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false })
    }

    /// Login, unlock and sync answered.
    fn logged_in(mock: &MockCommandRunner) {
        mock.push_ok("You are logged in!");
        mock.push_ok(SESSION);
        mock.push_ok("Syncing complete.");
    }

    fn github() -> Value {
        json!({
            "object": "item", "id": "11111111-aaaa-4bbb-8ccc-000000000001", "organizationId": null, "folderId": "f-work", "type": 1,
            "reprompt": 0, "name": "GitHub", "notes": "recovery codes in the safe", "favorite": true,
            "fields": [{ "name": "pin", "value": "1234", "type": 1 }],
            "login": {
                "uris": [{ "match": 1, "uri": "https://github.com/login" }, { "match": null, "uri": "androidapp://com.github.android" }],
                "username": "alice", "password": ITEM_PW, "totp": "jbsw y3dp ehpk 3pxp", "passwordRevisionDate": null,
                "fido2Credentials": [{ "credentialId": "cred-1", "rpId": "github.com" }]
            },
            "collectionIds": [], "revisionDate": "2026-12-01T10:00:00.123Z", "creationDate": "2026-01-01T00:00:00Z", "deletedDate": null,
            "passwordHistory": [{ "lastUsedDate": "2026-06-01T00:00:00Z", "password": "older-password" }]
        })
    }

    fn vault_items() -> String {
        json!([
            github(),
            { "id": "22222222-bbbb-4ccc-8ddd-000000000002", "type": 1, "name": "Ops console", "folderId": null, "collectionIds": ["c-ops"], "notes": null,
              "login": { "uris": [{ "match": null, "uri": "https://ops.example.com" }], "username": "ops", "password": "ops-pw", "totp": "otpauth://totp/Ops?secret=ABCDEF" },
              "revisionDate": "2026-12-02T00:00:00Z" },
            { "id": "33333333-cccc-4ddd-8eee-000000000003", "type": 2, "name": "A secure note", "notes": "x", "secureNote": { "type": 0 }, "revisionDate": "2026-12-03T00:00:00Z" },
            { "id": "55555555-eeee-4fff-8aaa-000000000005", "type": 1, "name": "Trashed", "login": { "username": "t", "password": "trashed-pw" }, "revisionDate": "2026-12-04T00:00:00Z", "deletedDate": "2026-12-04T00:00:00Z" }
        ])
        .to_string()
    }

    fn queue_pull(mock: &MockCommandRunner) {
        logged_in(mock);
        mock.push_ok(vault_items());
        mock.push_ok(json!([{ "id": "f-work", "name": "Work" }, { "id": null, "name": "No Folder" }]).to_string());
        mock.push_ok(json!([{ "id": "c-ops", "name": "Ops", "organizationId": "o-1" }]).to_string());
        mock.push_ok("You have logged out.");
    }

    fn assert_no_secret_in_args(mock: &MockCommandRunner) {
        for secret in [CLIENT_ID, CLIENT_SECRET, MASTER.trim(), SESSION, ITEM_PW, NEW_PW, TOKEN] {
            mock.assert_never_in_args(secret);
        }
    }

    fn args(mock: &MockCommandRunner) -> Vec<String> {
        mock.runs().iter().map(|run| run.args.join(" ")).collect()
    }

    #[tokio::test]
    async fn probe_finds_bw_and_bws_by_mode() {
        let ctx = |pairs: &[(&str, &str)]| ProbeContext { on_hub: true, settings: settings(pairs), ..Default::default() };
        let probe = |mock: MockCommandRunner, pairs: Vec<(&'static str, &'static str)>| async move {
            let found = BitwardenAdapter::with_runner(Arc::new(mock)).probe(&ctx(&pairs[..])).await;
            (found.state, found.detail.unwrap_or_default(), found.supports_writeback)
        };
        assert_eq!(probe(MockCommandRunner::new(), vec![]).await, (ProbeState::Missing, "bw_cli_missing".into(), true));
        assert_eq!(probe(MockCommandRunner::new().installed("bw"), vec![]).await, (ProbeState::Ready, "bw".into(), true));
        assert_eq!(probe(MockCommandRunner::new().installed("bws"), vec![("mode", "bws")]).await, (ProbeState::Ready, "bws".into(), false));
        assert_eq!(probe(MockCommandRunner::new().installed("bws"), vec![]).await, (ProbeState::Ready, "bws".into(), false), "only bws here: no write-back");
        assert_eq!(probe(MockCommandRunner::new().installed("bws"), vec![("auth", "api_key")]).await, (ProbeState::Missing, "bw_cli_missing".into(), true));
        assert_eq!(probe(MockCommandRunner::new().installed("bw"), vec![("auth", "secrets_manager")]).await, (ProbeState::Missing, "bws_cli_missing".into(), false));
        assert_eq!(probe(MockCommandRunner::new().installed("bw").installed("bws"), vec![("mode", "bw"), ("auth", "secrets_manager")]).await.0, ProbeState::Unavailable);
        assert_eq!(probe(MockCommandRunner::new().installed("bw"), vec![("server_url", "http://vault.example.org")]).await.1, "invalid_server_url");
        let caps = BitwardenAdapter::default().capabilities();
        assert!(caps.supports_writeback && caps.supports_jit && caps.supports_hub_cloud && !caps.supports_machine_local && caps.default_locality == SyncLocality::Hub);
        assert_eq!(BitwardenAdapter::default().provider(), VaultProvider::Bitwarden);
    }

    #[tokio::test]
    async fn bw_pull_against_vaultwarden_maps_folders_collections_and_totp() {
        let dir = root("pull");
        let mock = Arc::new(MockCommandRunner::new().installed("bw"));
        mock.push_ok("Saved setting `config`.");
        queue_pull(&mock);
        let req = PullRequest { source_id: "vs_a".into(), secrets: api_key(), settings: settings(&[("auth", "api_key"), ("server_url", "https://vault.example.org/")]), ..Default::default() };
        let batch = adapter(&mock, &dir).pull(&req).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.items.len(), 2, "a secure note is no login; one in the trash is gone");
        let gh = &batch.items[0];
        assert_eq!((gh.external_id.as_str(), gh.label.as_str(), gh.vault.as_deref()), ("11111111-aaaa-4bbb-8ccc-000000000001", "GitHub", Some("Work")));
        assert_eq!((gh.username.as_str(), gh.password.as_str(), gh.kind), ("alice", ITEM_PW, SecretKind::Password));
        assert_eq!(gh.urls, vec!["https://github.com/login".to_owned(), "androidapp://com.github.android".to_owned()]);
        assert_eq!(gh.totp_uri.as_deref(), Some("otpauth://totp/account?secret=JBSWY3DPEHPK3PXP"), "a bare key made a URI, its account fixed");
        assert_eq!(gh.notes.as_deref(), Some("recovery codes in the safe"));
        assert_eq!(gh.external_updated_at, Some(1_796_119_200_123));
        assert_eq!(gh.external_hash, format!("2026-12-01T10:00:00.123Z|{}", item_hash(SALT, gh)));
        let ops = &batch.items[1];
        assert_eq!((ops.vault.as_deref(), ops.totp_uri.as_deref(), ops.notes.as_deref()), (Some("Ops"), Some("otpauth://totp/Ops?secret=ABCDEF"), None));
        assert_eq!(
            args(&mock),
            vec![
                "config server https://vault.example.org --nointeraction",
                "login --apikey --nointeraction",
                "unlock --passwordenv BW_PASSWORD --raw --nointeraction",
                "sync --nointeraction",
                "list items --nointeraction",
                "list folders --nointeraction",
                "list collections --nointeraction",
                "logout --nointeraction",
            ]
        );
        let runs = mock.runs();
        assert!(runs.iter().all(|run| run.program == "bw" && run.env_keys.contains(&"BITWARDENCLI_APPDATA_DIR".to_owned())));
        assert!(runs[1].env_keys.contains(&"BW_CLIENTID".to_owned()) && runs[1].env_keys.contains(&"BW_CLIENTSECRET".to_owned()));
        assert!(runs[2].env_keys.contains(&"BW_PASSWORD".to_owned()) && !runs[2].env_keys.contains(&"BW_SESSION".to_owned()));
        assert!(runs[3..7].iter().all(|run| run.env_keys.contains(&"BW_SESSION".to_owned()) && !run.env_keys.contains(&"BW_PASSWORD".to_owned())));
        assert_no_secret_in_args(&mock);
        assert_wiped(&dir);

        // A scope by vault (a collection's name, any case) and by domain.
        let dir = root("pull-scope");
        let mock = Arc::new(MockCommandRunner::new().installed("bw"));
        queue_pull(&mock);
        queue_pull(&mock);
        let adapter = adapter(&mock, &dir);
        let scoped = PullRequest { scope: VaultSourceScope { vaults: vec!["ops".into()], ..Default::default() }, ..req.clone() };
        let scoped = PullRequest { settings: settings(&[]), ..scoped };
        let batch = adapter.pull(&scoped).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), vec!["Ops console"]);
        let by_domain = PullRequest { scope: VaultSourceScope { allow_domains: vec!["github.com".into()], ..Default::default() }, settings: settings(&[]), ..req.clone() };
        let batch = adapter.pull(&by_domain).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), vec!["GitHub"]);
        assert!(!args(&mock).iter().any(|a| a.starts_with("config")), "no server named: Bitwarden's own");
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn bw_failures_map_to_fixed_codes_and_leave_nothing_behind() {
        let dir = root("errors");
        let req = |secrets: SourceSecrets, pairs: &[(&str, &str)]| PullRequest { source_id: "vs_a".into(), secrets, settings: settings(pairs), ..Default::default() };
        let pull = |mock: &Arc<MockCommandRunner>, req: PullRequest| {
            let adapter = adapter(mock, &dir);
            async move { adapter.pull(&req).await.unwrap_err() }
        };

        let mock = Arc::new(MockCommandRunner::new());
        mock.push(failed("client_id or client_secret is incorrect. Try again."));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::BadCredential, "a bad API key");
        assert_eq!(times(&mock, "logout"), 0, "never logged in: nothing to log out of");

        let mock = Arc::new(MockCommandRunner::new());
        mock.push_ok("You are logged in!");
        mock.push(failed("Invalid master password."));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::BadCredential, "a wrong master password");
        assert_eq!(times(&mock, "logout"), 1, "logged out after a failure");

        let mock = Arc::new(MockCommandRunner::new());
        mock.push_ok("You are logged in!");
        mock.push(failed("Cryptography error, The decryption operation failed"));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::BadCredential, "as bw 2026.11 says it");

        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push(failed("Cryptography error, The decryption operation failed"));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::Provider("bw_failed".into()), "unlocked: the password was right");

        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push(failed("Vault is locked."));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::Locked);

        let mock = Arc::new(MockCommandRunner::new());
        mock.push_ok("You are logged in!");
        mock.push_ok("");
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::Locked, "no session key");

        let mock = Arc::new(MockCommandRunner::new());
        mock.push(Err(CliError::TimedOut));
        assert_eq!(pull(&mock, req(api_key(), &[])).await, SyncError::TimedOut);

        let mock = Arc::new(MockCommandRunner::new());
        mock.push(failed("FetchError: request to https://vault.example.org failed, reason: getaddrinfo ENOTFOUND"));
        assert_eq!(pull(&mock, req(api_key(), &[])).await.code(), "provider_error");

        let mock = Arc::new(MockCommandRunner::new());
        assert_eq!(pull(&mock, req(api_key(), &[])).await.code(), "provider_unavailable", "bw not installed");

        // Refused before anything runs.
        let mock = Arc::new(MockCommandRunner::new());
        for (secrets, pairs) in [
            (api_key(), vec![("server_url", "http://vault.example.org")]),
            (api_key(), vec![("server_url", "https://me:pw@vault.example.org")]),
            (api_key(), vec![("server_url", "file:///etc/passwd")]),
            (api_key(), vec![("mode", "bw"), ("auth", "secrets_manager")]),
            (api_key(), vec![("mode", "keeper")]),
            (SourceSecrets::default(), vec![]),
            (token(json!({ "client_id": CLIENT_ID, "client_secret": CLIENT_SECRET }).to_string()), vec![]),
            (token("{not json".into()), vec![]),
            (token(TOKEN.into()), vec![("mode", "bw")]),
        ] {
            assert_eq!(pull(&mock, req(secrets, &pairs[..])).await.code(), "invalid");
        }
        assert!(mock.runs().is_empty());
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn a_live_fetch_pull_carries_no_value() {
        let dir = root("live-pull");
        let mock = Arc::new(MockCommandRunner::new().installed("bw").installed("bws"));
        let req = PullRequest { source_id: "vs_a".into(), secrets: api_key(), ..Default::default() };
        queue_pull(&mock);
        let mirrored = adapter(&mock, &dir).pull(&req).await.unwrap();
        queue_pull(&mock);
        assert_live_pull_carries_no_value(adapter(&mock, &dir), req, &mirrored, &[ITEM_PW, "ops-pw", "JBSWY3DPEHPK3PXP", "ABCDEF", "recovery codes in the safe"]).await;

        // Secrets Manager's too.
        let answers = || {
            mock.push_ok(json!([{ "id": "aaaa0001-0000-4000-8000-000000000001", "projectId": "p-1", "key": "DB_PASSWORD", "value": ITEM_PW, "note": "rotated by hand", "revisionDate": "2026-12-05T00:00:00Z" }]).to_string());
            mock.push_ok(json!([{ "id": "p-1", "name": "Backend" }]).to_string());
        };
        let req = PullRequest { source_id: "vs_b".into(), secrets: token(TOKEN.into()), ..Default::default() };
        answers();
        let mirrored = adapter(&mock, &dir).pull(&req).await.unwrap();
        answers();
        assert_live_pull_carries_no_value(adapter(&mock, &dir), req, &mirrored, &[ITEM_PW, "rotated by hand"]).await;
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn bws_pulls_and_fetches_but_never_writes_back() {
        let dir = root("bws");
        let secret = |id: &str, value: &str| json!({ "object": "secret", "id": id, "organizationId": "o-1", "projectId": "p-1", "key": "DB_PASSWORD", "value": value, "note": "", "creationDate": "2026-12-01T00:00:00Z", "revisionDate": "2026-12-05T00:00:00Z" });
        let mock = Arc::new(MockCommandRunner::new().installed("bws"));
        mock.push_ok(json!([secret("aaaa0001-0000-4000-8000-000000000001", ITEM_PW)]).to_string());
        mock.push_ok(json!([{ "id": "p-1", "name": "Backend", "organizationId": "o-1" }]).to_string());
        let adapter = adapter(&mock, &dir);
        // A bare token, no mode set: Secrets Manager.
        let req = PullRequest { source_id: "vs_b".into(), secrets: token(TOKEN.into()), settings: settings(&[("server_url", "https://vault.bitwarden.eu")]), ..Default::default() };
        let batch = adapter.pull(&req).await.unwrap();
        assert!(batch.complete);
        let item = &batch.items[0];
        assert_eq!((item.label.as_str(), item.password.as_str(), item.vault.as_deref(), item.notes.as_deref()), ("DB_PASSWORD", ITEM_PW, Some("Backend"), None));
        assert_eq!(item.external_updated_at, Some(1_796_428_800_000));
        assert!(item.external_hash.starts_with("2026-12-05T00:00:00Z|h1:"));
        assert_eq!(args(&mock), vec!["--output json --color no secret list", "--output json --color no project list"]);
        assert!(mock.runs().iter().all(|run| run.program == "bws" && run.env_keys == vec!["BWS_ACCESS_TOKEN".to_owned(), "BWS_CONFIG_FILE".to_owned(), "BWS_SERVER_URL".to_owned()]));

        // As the setup form sends it: `auth` and a JSON token.
        let json_token = token(json!({ "access_token": TOKEN }).to_string());
        mock.push_ok(secret("aaaa0001-0000-4000-8000-000000000001", ITEM_PW).to_string());
        let fetch = JitFetchRequest { source_id: "vs_b".into(), external_id: "aaaa0001-0000-4000-8000-000000000001".into(), vault: None, secrets: json_token.clone(), settings: settings(&[("auth", "secrets_manager")]) };
        let fetched = adapter.jit_fetch(&fetch).await.unwrap();
        assert_eq!(fetched.password, ITEM_PW);
        assert_eq!(args(&mock).last().unwrap(), "--output json --color no secret get aaaa0001-0000-4000-8000-000000000001");
        mock.push(failed("Error: Resource not found."));
        assert_eq!(adapter.jit_fetch(&JitFetchRequest { external_id: "aaaa0002".into(), ..fetch.clone() }).await.unwrap_err(), SyncError::NotFound);
        mock.push(failed("Error: Access token is not in a valid format."));
        assert_eq!(adapter.jit_fetch(&fetch).await.unwrap_err(), SyncError::BadCredential);
        assert_eq!(adapter.jit_fetch(&JitFetchRequest { external_id: "--help".into(), ..fetch.clone() }).await.unwrap_err().code(), "invalid");

        let runs = mock.runs().len();
        let push = PushRequest { source_id: "vs_b".into(), op: WritebackOp::Upsert, item: ExternalItem::new("aaaa0001", "DB_PASSWORD").with(|i| i.password = NEW_PW.into()), base_revision: None, changed: [ItemField::Password].into_iter().collect(), urls_given: None, secrets: json_token, settings: settings(&[]) };
        assert_eq!(adapter.push(&push).await.unwrap_err(), SyncError::ReadOnly, "bws takes a value only on its arguments");
        assert_eq!(mock.runs().len(), runs, "nothing run");
        assert_no_secret_in_args(&mock);
        assert_wiped(&dir);
    }

    fn push_req(op: WritebackOp, item: ExternalItem, base: Option<String>, changed: &[ItemField]) -> PushRequest {
        PushRequest { source_id: "vs_a".into(), op, item, base_revision: base, changed: changed.iter().copied().collect(), urls_given: None, secrets: api_key(), settings: settings(&[("mode", "bw")]) }
    }

    fn base_of(value: &Value) -> String {
        bw_item(value, &Names::default(), SALT).unwrap().external_hash.clone()
    }

    #[tokio::test]
    async fn bw_push_patches_on_the_current_revision_and_never_over_a_newer_one() {
        let dir = root("push");
        let id = "11111111-aaaa-4bbb-8ccc-000000000001";
        let mine = ExternalItem::new(id, "GitHub").with(|i| i.password = NEW_PW.into());

        // A patch: only the password, sent base64 on standard input.
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(github().to_string());
        let mut edited = github();
        edited["login"]["password"] = json!(NEW_PW);
        edited["revisionDate"] = json!("2027-01-02T03:04:05Z");
        mock.push_ok(edited.to_string());
        mock.push_ok("You have logged out.");
        let outcome = adapter(&mock, &dir).push(&push_req(WritebackOp::Upsert, mine.clone(), Some(base_of(&github())), &[ItemField::Password])).await.unwrap();
        let (external_id, new_hash, updated_at) = match outcome {
            PushOutcome::Applied { external_id, new_hash, updated_at } => (external_id, new_hash, updated_at),
            other => panic!("{other:?}"),
        };
        assert_eq!((external_id.as_str(), updated_at), (id, Some(1_798_859_045_000)));
        assert_eq!(new_hash, base_of(&edited));
        let mut expected = github();
        patch_bw(&mut expected, &mine, &[ItemField::Password].into_iter().collect(), UrlsHad::default()).unwrap();
        assert!(mock.any_input_contains(&encoded(&expected).unwrap()), "the patched item, whole, on standard input");
        assert!(!mock.any_input_contains(NEW_PW.as_bytes()), "never in the clear");
        let runs = mock.runs();
        let edit = runs.iter().find(|run| run.args.first().map(String::as_str) == Some("edit")).unwrap();
        assert_eq!(edit.args, vec!["edit", "item", id, "--nointeraction"]);
        assert!(edit.stdin_bytes.is_some_and(|n| n > 0) && edit.env_keys.contains(&"BW_SESSION".to_owned()));
        assert_no_secret_in_args(&mock);

        // Upstream changed since: its item comes back, nothing written.
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(github().to_string());
        mock.push_ok("You have logged out.");
        match adapter(&mock, &dir).push(&push_req(WritebackOp::Upsert, mine.clone(), Some("2026-11-01T00:00:00Z|h1:stale".into()), &[ItemField::Password])).await.unwrap() {
            PushOutcome::Conflict { upstream } => assert_eq!((upstream.password.as_str(), upstream.external_hash.clone()), (ITEM_PW, base_of(&github()))),
            other => panic!("{other:?}"),
        }
        assert!(!args(&mock).iter().any(|a| a.starts_with("edit")));

        // Missing upstream: not found.
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push(failed("Not found."));
        assert_eq!(adapter(&mock, &dir).push(&push_req(WritebackOp::Upsert, mine.clone(), Some(base_of(&github())), &[ItemField::Password])).await.unwrap_err(), SyncError::NotFound);

        // A delete: on the current revision only, to the trash.
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(github().to_string());
        mock.push_ok("");
        mock.push_ok("You have logged out.");
        let outcome = adapter(&mock, &dir).push(&push_req(WritebackOp::Delete, mine.clone(), Some(base_of(&github())), &[])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: id.into(), new_hash: String::new(), updated_at: None });
        assert!(args(&mock).contains(&format!("delete item {id} --nointeraction")));
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(github().to_string());
        mock.push_ok("You have logged out.");
        assert!(matches!(adapter(&mock, &dir).push(&push_req(WritebackOp::Delete, mine.clone(), Some("stale".into()), &[])).await.unwrap(), PushOutcome::Conflict { .. }));
        assert!(!args(&mock).iter().any(|a| a.starts_with("delete")), "never deleted over a newer one");
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push(failed("Not found."));
        assert!(matches!(adapter(&mock, &dir).push(&push_req(WritebackOp::Delete, mine.clone(), Some("any".into()), &[])).await.unwrap(), PushOutcome::Applied { .. }), "already gone");
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn bw_push_creates_a_new_login_whole_in_its_folder() {
        let dir = root("create");
        let new = ExternalItem::new("", "Example").with(|i| {
            i.username = "bob".into();
            i.password = NEW_PW.into();
            i.urls = vec!["https://example.com/login".into()];
            i.vault = Some("work".into());
        });
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(json!([{ "id": "f-work", "name": "Work" }]).to_string());
        let created = json!({ "id": "44444444-dddd-4eee-8fff-000000000004", "type": 1, "name": "Example", "folderId": "f-work", "login": { "username": "bob", "password": NEW_PW, "uris": [{ "match": null, "uri": "https://example.com/login" }] }, "revisionDate": "2027-01-02T03:04:05Z" });
        mock.push_ok(created.to_string());
        mock.push_ok("You have logged out.");
        let outcome = adapter(&mock, &dir).push(&push_req(WritebackOp::Upsert, new.clone(), None, &ItemField::ALL)).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: "44444444-dddd-4eee-8fff-000000000004".into(), new_hash: base_of(&created), updated_at: Some(1_798_859_045_000) });
        assert!(mock.any_input_contains(&encoded(&new_bw_item(&new, Some("f-work".into()))).unwrap()));
        assert!(args(&mock).contains(&"create item --nointeraction".to_owned()));
        assert!(!mock.any_input_contains(NEW_PW.as_bytes()));
        assert_no_secret_in_args(&mock);
        assert_wiped(&dir);
    }

    /// A login numbered `n`, as `bw` lists it, and the write-back changing its
    /// password.
    fn numbered(n: usize) -> (Value, PushRequest) {
        let id = format!("11111111-aaaa-4bbb-8ccc-{n:012}");
        let mut upstream = github();
        upstream["id"] = json!(id);
        let req = push_req(WritebackOp::Upsert, ExternalItem::new(id, "GitHub").with(|i| i.password = NEW_PW.into()), Some(base_of(&upstream)), &[ItemField::Password]);
        (upstream, req)
    }

    /// A batch's answers, and its own error.
    async fn pushed(adapter: &BitwardenAdapter, reqs: &[PushRequest]) -> (Vec<Result<PushOutcome, SyncError>>, Result<(), SyncError>) {
        let answers = PushAnswers::default();
        let ended = adapter.push_batch(reqs, &answers).await;
        (answers.take(), ended)
    }

    fn times(mock: &MockCommandRunner, start: &str) -> usize {
        args(mock).iter().filter(|a| a.starts_with(start)).count()
    }

    #[tokio::test]
    async fn bw_writes_a_batch_back_in_one_session() {
        let dir = root("batch");
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        let mut reqs = Vec::new();
        for n in 0..12 {
            let (upstream, mut req) = numbered(n);
            mock.push_ok(upstream.to_string());
            // One changed upstream meanwhile, one gone: theirs alone.
            match n {
                3 => req.base_revision = Some("2026-11-01T00:00:00Z|h1:stale".into()),
                _ => mock.push_ok(upstream.to_string()),
            }
            reqs.push(req);
        }
        mock.push(failed("Not found."));
        reqs.push(numbered(12).1);
        mock.push_ok("You have logged out.");
        let (done, ended) = pushed(&adapter(&mock, &dir), &reqs).await;
        assert_eq!((done.len(), ended), (13, Ok(())), "an answer each");
        for (n, answer) in done.iter().enumerate() {
            match n {
                3 => assert!(matches!(answer, Ok(PushOutcome::Conflict { .. })), "{n}: {answer:?}"),
                12 => assert_eq!(answer, &Err(SyncError::NotFound)),
                _ => assert!(matches!(answer, Ok(PushOutcome::Applied { external_id, .. }) if *external_id == reqs[n].item.external_id), "{n}: {answer:?}"),
            }
        }
        for once in ["login --apikey", "unlock", "sync", "logout"] {
            assert_eq!(times(&mock, once), 1, "`bw {once}` once for them all");
        }
        assert_eq!((times(&mock, "get item"), times(&mock, "edit item")), (13, 11));
        assert_no_secret_in_args(&mock);
        assert_wiped(&dir);
        assert_eq!(pushed(&adapter(&mock, &dir), &[]).await, (Vec::new(), Ok(())));
        assert_eq!(times(&mock, "login"), 1, "nothing to write, no login");
    }

    #[tokio::test]
    async fn bw_stops_a_batch_at_an_error_of_the_whole_session() {
        let dir = root("batch-stops");
        let reqs: Vec<PushRequest> = (0..12).map(|n| numbered(n).1).collect();
        // The login refused: an error of no item's, none of them tried.
        for (said, expected) in [("Too many login requests. Try again later.", SyncError::Provider("rate_limited".into())), ("client_id or client_secret is incorrect. Try again.", SyncError::BadCredential), ("Something odd", SyncError::Provider("bw_failed".into()))] {
            let mock = Arc::new(MockCommandRunner::new());
            mock.push(failed(said));
            assert_eq!(pushed(&adapter(&mock, &dir), &reqs).await, (Vec::new(), Err(expected)), "{said}");
            assert_eq!((times(&mock, "login"), times(&mock, "get"), times(&mock, "logout")), (1, 0, 0));
        }
        // Nor is anything run where its settings or credential cannot be used.
        for (server, credential, detail) in [("http://127.0.0.1", api_key(), "server_url_https_required"), ("https://vault.example.org", token(json!({ "client_id": CLIENT_ID }).to_string()), "credential_incomplete")] {
            let mock = Arc::new(MockCommandRunner::new());
            let reqs: Vec<PushRequest> = reqs.iter().cloned().map(|req| PushRequest { settings: settings(&[("mode", "bw"), ("server_url", server)]), secrets: credential.clone(), ..req }).collect();
            assert_eq!(pushed(&adapter(&mock, &dir), &reqs).await, (Vec::new(), Err(SyncError::Invalid(detail.into()))));
            assert!(mock.runs().is_empty());
        }
        // Midway, by each of them: what was written is told, the rest never tried.
        for (said, expected) in [
            ("429 Too Many Requests", SyncError::Provider("rate_limited".into())),
            ("Vault is locked.", SyncError::Locked),
            ("connect ECONNREFUSED 10.0.0.2:443", SyncError::Provider("server_unreachable".into())),
        ] {
            let mock = Arc::new(MockCommandRunner::new());
            logged_in(&mock);
            for n in 0..2 {
                mock.push_ok(numbered(n).0.to_string());
                mock.push_ok(numbered(n).0.to_string());
            }
            mock.push_ok(numbered(2).0.to_string());
            mock.push(failed(said));
            mock.push_ok("You have logged out.");
            let (done, ended) = pushed(&adapter(&mock, &dir), &reqs).await;
            assert_eq!(ended, Ok(()));
            assert!(done.len() == 3 && done[..2].iter().all(|one| matches!(one, Ok(PushOutcome::Applied { .. }))), "{said}: {done:?}");
            assert_eq!(done[2], Err(expected), "{said}");
            assert_eq!((times(&mock, "get item"), times(&mock, "logout")), (3, 1), "{said}");
        }
        // One item's own trouble stops no other.
        for (said, expected) in [("Cryptography error, The decryption operation failed", SyncError::Provider("bw_failed".into())), ("invalid_grant", SyncError::BadCredential)] {
            let mock = Arc::new(MockCommandRunner::new());
            logged_in(&mock);
            mock.push(failed(said));
            mock.push_ok(numbered(1).0.to_string());
            mock.push_ok(numbered(1).0.to_string());
            mock.push_ok("You have logged out.");
            let (done, ended) = pushed(&adapter(&mock, &dir), &reqs[..2]).await;
            assert_eq!((done.len(), &done[0], ended), (2, &Err(expected), Ok(())), "{said}");
            assert!(matches!(done[1], Ok(PushOutcome::Applied { .. })), "{said}: {done:?}");
        }
        assert_wiped(&dir);
    }

    /// A CLI whose every run's time limit is noted.
    #[derive(Default)]
    struct Timed {
        inner: MockCommandRunner,
        limits: std::sync::Mutex<Vec<(String, Duration)>>,
    }

    #[async_trait]
    impl CommandRunner for Timed {
        async fn run(&self, spec: &CliSpec) -> Result<CliOutput, CliError> {
            self.limits.lock().unwrap().push((spec.args[0].clone(), spec.timeout));
            self.inner.run(spec).await
        }

        fn which(&self, bin: &str) -> Option<PathBuf> {
            self.inner.which(bin)
        }
    }

    /// VS-4R1 P2-1: late, a batch begins no other item, its calls last no
    /// longer than there is time, and it still logs out.
    #[tokio::test]
    async fn a_late_batch_ends_after_its_item_and_logs_out() {
        let dir = root("batch-late");
        let timed = Arc::new(Timed::default());
        logged_in(&timed.inner);
        timed.inner.push_ok(numbered(0).0.to_string());
        timed.inner.push_ok(numbered(0).0.to_string());
        timed.inner.push_ok("You have logged out.");
        let reqs: Vec<PushRequest> = (0..3).map(|n| numbered(n).1).collect();
        let now = Instant::now();
        let answers = PushAnswers::within(now, now + Duration::from_secs(60));
        let adapter = BitwardenAdapter::with_runner(timed.clone()).with_appdata_root(dir.clone());
        assert_eq!(adapter.push_batch(&reqs, &answers).await, Ok(()));
        let told = answers.take();
        assert!(told.len() == 1 && told[0].is_ok(), "{told:?}");
        let limits = timed.limits.lock().unwrap().clone();
        assert_eq!(limits.iter().map(|(run, _)| run.as_str()).collect::<Vec<_>>(), ["login", "unlock", "sync", "get", "edit", "logout"]);
        assert!(limits[2..5].iter().all(|(_, limit)| *limit <= Duration::from_secs(60)), "{limits:?}");
        assert_eq!(limits[5].1, PUSH_CLOSE_MOST, "its closing has a time of its own");
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn a_batch_is_never_written_in_another_accounts_session() {
        let dir = root("batch-accounts");
        let mock = Arc::new(MockCommandRunner::new());
        let mut reqs: Vec<PushRequest> = (0..2).map(|n| numbered(n).1).collect();
        reqs[1].secrets = token(json!({ "client_id": "user.other-client", "client_secret": CLIENT_SECRET, "master_password": MASTER }).to_string());
        for n in 0..2 {
            logged_in(&mock);
            mock.push_ok(numbered(n).0.to_string());
            mock.push_ok(numbered(n).0.to_string());
            mock.push_ok("You have logged out.");
        }
        let (done, _) = pushed(&adapter(&mock, &dir), &reqs).await;
        assert!(done.len() == 2 && done.iter().all(Result::is_ok), "{done:?}");
        assert_eq!(times(&mock, "login"), 2, "each in its own");
        // A `bws` source writes nothing back, and runs nothing.
        let mock = Arc::new(MockCommandRunner::new());
        for req in &mut reqs {
            req.secrets = token(TOKEN.into());
            req.settings = settings(&[]);
        }
        assert_eq!(pushed(&adapter(&mock, &dir), &reqs).await, (vec![Err(SyncError::ReadOnly), Err(SyncError::ReadOnly)], Ok(())));
        assert!(mock.runs().is_empty());
        assert_wiped(&dir);
    }

    #[test]
    fn a_patch_keeps_everything_pill_does_not_hold() {
        let mut item = github();
        let mine = ExternalItem::new("x", " GitHub (work) ").with(|i| {
            i.username = "alice2".into();
            i.urls = vec!["https://GitHub.com/login".into(), "https://gist.github.com/".into()];
            i.totp_uri = Some("otpauth://totp/GitHub?secret=NEWSEED".into());
            i.notes = None;
            i.password = "ignored: not changed".into();
        });
        patch_bw(&mut item, &mine, &[ItemField::Label, ItemField::Username, ItemField::Urls, ItemField::TotpUri, ItemField::Notes, ItemField::Unknown].into_iter().collect(), UrlsHad::default()).unwrap();
        assert_eq!(item["name"], json!("GitHub (work)"));
        assert_eq!(item["notes"], Value::Null);
        assert_eq!(item["login"]["username"], json!("alice2"));
        assert_eq!(item["login"]["password"], json!(ITEM_PW), "unchanged field untouched");
        assert_eq!(item["login"]["totp"], json!("otpauth://totp/GitHub?secret=NEWSEED"));
        assert_eq!(
            item["login"]["uris"],
            json!([{ "match": 1, "uri": "https://github.com/login" }, { "match": null, "uri": "androidapp://com.github.android" }, { "match": null, "uri": "https://gist.github.com/" }]),
            "a kept uri stays as upstream wrote it, match rule and all; an app link Pill cannot read stays; a new one is added"
        );
        let original = github();
        for key in ["fields", "passwordHistory", "collectionIds", "favorite", "reprompt", "folderId", "revisionDate"] {
            assert_eq!(item[key], original[key], "{key} kept");
        }
        assert_eq!(item["login"]["fido2Credentials"], original["login"]["fido2Credentials"], "passkeys kept");
    }

    #[test]
    fn the_pure_pieces_read_as_bitwarden_writes_them() {
        assert_eq!(millis_of("1970-01-01T00:00:01.5Z"), Some(1_500));
        assert_eq!(millis_of("2000-03-01T00:00:00+01:00"), Some(951_865_200_000));
        assert_eq!(millis_of("2027-01-02T03:04:05.000000Z"), Some(1_798_859_045_000));
        for bad in ["", "yesterday", "2026-13-01T00:00:00Z", "2026-12-01T00:00:00.Z", "2026-12-01T00:00:00+0x:00"] {
            assert_eq!(millis_of(bad), None, "{bad}");
        }
        assert_eq!(totp_uri_of(""), None);
        assert_eq!(totp_uri_of("jbsw y3dp-ehpk 3pxp==").as_deref(), Some("otpauth://totp/account?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(totp_uri_of("OTPAUTH://totp/x?secret=A").as_deref(), Some("OTPAUTH://totp/x?secret=A"));
        assert_eq!(totp_uri_of("steam://ABC").as_deref(), Some("steam://ABC"));
        assert_eq!(totp_uri_of("not base32!").as_deref(), Some("not base32!"));
        // The item's name is no part of it: a rename never reads as a new key.
        let named = |name: &str| bw_item(&json!({ "id": "a-1", "type": 1, "name": name, "login": { "password": "p", "totp": "JBSWY3DPEHPK3PXP" } }), &Names::default(), SALT).unwrap();
        assert_eq!(named("GitHub").totp_uri, named("GitHub (work)").totp_uri);
        let id = device_id(Some("https://vault.example.org"), CLIENT_ID);
        assert_eq!(id, device_id(Some("https://vault.example.org"), CLIENT_ID), "stable");
        assert_ne!(id, device_id(Some("https://vault.example.org"), "user.other"));
        assert_ne!(id, device_id(None, CLIENT_ID));
        assert!(uuid_v4(&id), "{id}");
        assert_eq!(toml_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        let url = |value: &str| server_url(&settings(&[("server_url", value)]));
        assert_eq!(url("https://vault.bitwarden.eu/").unwrap().as_deref(), Some("https://vault.bitwarden.eu"));
        assert_eq!(url("https://vw.example.org:8443/base").unwrap().as_deref(), Some("https://vw.example.org:8443/base"));
        for plain in ["http://vault.example.org", "HTTP://vault.example.org", "http://localhost:8080", "http://127.0.0.1", "http://[::1]:8080"] {
            let refused = url(plain).unwrap_err();
            assert_eq!((refused.code(), refused.detail()), ("invalid", Some("server_url_https_required")), "{plain}: this machine too");
        }
        for ok in ["https://localhost:8443", "https://127.0.0.1", "HTTPS://vault.example.org"] {
            assert_eq!(url(ok).unwrap().as_deref(), Some(ok));
        }
        for bad in ["ftp://vault.example.org", "https://user@vault.example.org", "https://vault.example.org/?x=1", "https://", "vault.example.org", "https://a b"] {
            assert!(url(bad).is_err(), "{bad}");
        }
        assert!(checked_id("11111111-aaaa-4bbb-8ccc-000000000001").is_ok());
        for bad in ["", "--session", "-x", "a b", "a;b", "GitHub login"] {
            assert!(checked_id(bad).is_err(), "{bad}");
        }
        let fail = |text: &str| CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(text.as_bytes().to_vec()), truncated: false };
        assert_eq!(bw_failure(&fail("You are not logged in.")), SyncError::Locked);
        // As `bw` 2026.11.2 and Vaultwarden say them.
        for text in ["The decryption operation failed. The provided key is incorrect.", "Cryptography error, The decryption operation failed", "Incorrect client_secret", "client_id or client_secret is incorrect. Try again."] {
            assert_eq!(bw_failure(&fail(text)), SyncError::BadCredential, "{text}");
        }
        for text in ["Too many login requests. Try again later.", "429 Too Many Requests", "Rate limit exceeded. Try again later.", "invalid_grant: Too many login requests"] {
            let limited = bw_failure(&fail(text));
            assert_eq!((limited.status_code().as_str(), limited.permanent()), ("rate_limited", false), "{text}");
        }
        // An account's key that is wrong whichever way it is (VS-4R4): only
        // the owner can mend it.
        for text in ["Invalid client_id", "Invalid API Key; Organization API Key currently not supported"] {
            assert_eq!(bw_failure(&fail(text)), SyncError::BadCredential, "{text}");
            assert!(pill_proto::vault::error_halts(&bw_failure(&fail(text)).status_code()), "{text}");
        }
        for (status, code) in [(429, "rate_limited"), (502, "server_unreachable"), (503, "server_unreachable"), (504, "server_unreachable"), (500, "bw_failed"), (400, "bw_failed")] {
            let answered = fail(&format!("ErrorResponse {{ response: null, statusCode: {status} }}"));
            for err in [bw_failure(&answered), bw_unlocked_failure(&answered)] {
                assert_eq!((err.status_code().as_str(), err.permanent()), (code, false), "{status}");
            }
        }
        assert_eq!(bw_failure(&fail("ErrorResponse { response: '<html>Upstream not found</html>', statusCode: 502 }")), SyncError::Provider(SERVER_UNREACHABLE.into()), "the proxy's page is of no item");
        assert_eq!(bw_failure(&fail("Not found.")), SyncError::NotFound);
        assert_eq!(bw_failure(&fail("Insecure URL not allowed. All URLs must use HTTPS.")), SyncError::Invalid("server_url_https_required".into()));
        assert_eq!(bw_failure(&fail("Something odd ITEM-SECRET")).code(), "provider_error");
        assert!(!format!("{}", bw_failure(&fail("Something odd ITEM-SECRET"))).contains("ITEM-SECRET"), "never its words");
        assert_eq!(bws_failure(&fail("Error: Received error message from server: [401 Unauthorized]")), SyncError::BadCredential);
    }

    #[test]
    fn a_state_folder_is_private_and_removed_when_it_goes() {
        let dir = root("appdata");
        let appdata = AppData::new(&dir, "pill-bw").unwrap();
        let path = appdata.home.path.clone();
        #[cfg_attr(not(unix), allow(unused_variables))]
        let file = appdata.write_private("data.json", b"{}").unwrap();
        assert!(appdata.write_private("data.json", b"{}").is_err(), "never over one there");
        #[cfg(unix)]
        {
            assert_eq!(mode_of(&std::fs::metadata(&path).unwrap()), 0o700);
            assert_eq!(mode_of(&std::fs::metadata(&file).unwrap()), 0o600);
        }
        let other = AppData::new(&dir, "pill-bw").unwrap();
        assert_ne!(other.home.path, path, "each call its own");
        drop(appdata);
        drop(other);
        assert!(!path.exists());
        assert_wiped(&dir);
    }

    #[test]
    fn a_registry_built_by_default_has_this_adapter() {
        let registry = ProviderRegistry::with_defaults();
        assert_eq!(registry.get(VaultProvider::Bitwarden).unwrap().provider(), VaultProvider::Bitwarden);
        assert!(!format!("{:?}", BitwardenAdapter::default()).is_empty());
    }

    fn uuid_v4(id: &str) -> bool {
        let groups: Vec<&str> = id.split('-').collect();
        groups.iter().map(|g| g.len()).collect::<Vec<_>>() == vec![8, 4, 4, 4, 12]
            && id.bytes().all(|b| b == b'-' || b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && groups[2].starts_with('4')
            && matches!(groups[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b')
    }

    fn mode_of(meta: &std::fs::Metadata) -> u32 {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o777
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            0
        }
    }

    /// What one run was handed, read from its state folder while it ran.
    #[derive(Clone, Debug, Default)]
    struct Peeked {
        args: Vec<String>,
        env_remove: Vec<String>,
        data_json: Option<String>,
        data_json_mode: Option<u32>,
        bws_config: Option<String>,
    }

    /// A scripted CLI ([`MockCommandRunner`]) that also reads, at each run,
    /// what its environment points at.
    #[derive(Default)]
    struct Peeking {
        inner: MockCommandRunner,
        seen: std::sync::Mutex<Vec<Peeked>>,
    }

    impl Peeking {
        fn seen(&self) -> Vec<Peeked> {
            self.seen.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl CommandRunner for Peeking {
        async fn run(&self, spec: &CliSpec) -> Result<CliOutput, CliError> {
            let env = |key: &str| spec.env.iter().find(|(k, _)| k == key).map(|(_, v)| PathBuf::from(v.as_str()));
            let data = env("BITWARDENCLI_APPDATA_DIR").map(|dir| dir.join("data.json"));
            let peeked = Peeked {
                args: spec.args.clone(),
                env_remove: spec.env_remove.clone(),
                data_json: data.as_ref().and_then(|path| std::fs::read_to_string(path).ok()),
                data_json_mode: data.as_ref().and_then(|path| std::fs::metadata(path).ok()).map(|meta| mode_of(&meta)),
                bws_config: env("BWS_CONFIG_FILE").and_then(|path| std::fs::read_to_string(path).ok()),
            };
            self.seen.lock().unwrap().push(peeked);
            self.inner.run(spec).await
        }

        fn which(&self, bin: &str) -> Option<PathBuf> {
            self.inner.which(bin)
        }
    }

    fn app_id(peeked: &Peeked) -> String {
        let seeded: Value = serde_json::from_str(peeked.data_json.as_deref().expect("data.json seeded")).unwrap();
        let id = str_at(&seeded, "global_applicationId_appId").to_owned();
        assert_eq!(str_at(&seeded, "appId"), id, "the older CLIs' key too");
        id
    }

    #[tokio::test]
    async fn bw_jit_fetch_runs_as_one_stable_device_in_a_scrubbed_folder() {
        let dir = root("jit");
        let id = "11111111-aaaa-4bbb-8ccc-000000000001";
        let fetch = |secrets: SourceSecrets| JitFetchRequest { source_id: "vs_a".into(), external_id: id.into(), vault: None, secrets, settings: settings(&[("auth", "api_key"), ("server_url", "https://vault.example.org")]) };
        let run = |secrets: SourceSecrets, answer: Value| {
            let peek = Arc::new(Peeking::default());
            peek.inner.push_ok("Saved setting `config`.");
            logged_in(&peek.inner);
            peek.inner.push_ok(answer.to_string());
            peek.inner.push_ok("You have logged out.");
            let adapter = BitwardenAdapter::with_runner(peek.clone()).with_appdata_root(dir.clone());
            let req = fetch(secrets);
            async move { (adapter.jit_fetch(&req).await, peek) }
        };

        let (fetched, peek) = run(api_key(), github()).await;
        let fetched = fetched.unwrap();
        assert_eq!((fetched.external_id.as_str(), fetched.password.as_str(), fetched.external_hash.clone()), (id, ITEM_PW, base_of(&github())));
        let seen = peek.seen();
        assert_eq!(
            seen.iter().map(|p| p.args.join(" ")).collect::<Vec<_>>(),
            vec![
                "config server https://vault.example.org --nointeraction",
                "login --apikey --nointeraction",
                "unlock --passwordenv BW_PASSWORD --raw --nointeraction",
                "sync --nointeraction",
                format!("get item {id} --nointeraction").as_str(),
                "logout --nointeraction",
            ]
        );
        // Seeded before the first run, private, and the same device each call.
        let first = app_id(&seen[0]);
        assert!(uuid_v4(&first), "{first}");
        assert_eq!(seen[0].data_json_mode, Some(if cfg!(unix) { 0o600 } else { 0 }));
        assert!(seen.iter().all(|p| app_id(p) == first));
        for p in &seen {
            for key in INHERITED {
                assert!(p.env_remove.iter().any(|removed| removed == key), "{key} inherited by `{}`", p.args.join(" "));
            }
        }
        peek.inner.assert_never_in_args(CLIENT_SECRET);
        peek.inner.assert_never_in_args(MASTER.trim());
        peek.inner.assert_never_in_args(SESSION);

        let (_, again) = run(api_key(), github()).await;
        assert_eq!(app_id(&again.seen()[0]), first, "the same source: the same device");
        let other = token(json!({ "client_id": "user.other-client", "client_secret": CLIENT_SECRET, "master_password": MASTER }).to_string());
        let (_, other) = run(other, github()).await;
        assert_ne!(app_id(&other.seen()[0]), first, "another account: another device");

        // In the trash: gone, never its values.
        let mut trashed = github();
        trashed["deletedDate"] = json!("2026-12-10T00:00:00Z");
        let (fetched, _) = run(api_key(), trashed).await;
        assert_eq!(fetched.unwrap_err(), SyncError::NotFound);
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn bw_delete_of_an_item_already_in_the_trash_is_done_not_a_conflict() {
        let dir = root("trash");
        let mut trashed = github();
        trashed["deletedDate"] = json!("2026-12-10T00:00:00Z");
        trashed["revisionDate"] = json!("2026-12-10T00:00:00Z");
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(trashed.to_string());
        mock.push_ok("You have logged out.");
        let mine = ExternalItem::new("11111111-aaaa-4bbb-8ccc-000000000001", "GitHub");
        let outcome = adapter(&mock, &dir).push(&push_req(WritebackOp::Delete, mine.clone(), Some(base_of(&github())), &[])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { .. }), "{outcome:?}");
        assert!(!args(&mock).iter().any(|a| a.starts_with("delete")), "nothing more to delete");
        // An edit of one in the trash: not found.
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(trashed.to_string());
        mock.push_ok("You have logged out.");
        let edit = push_req(WritebackOp::Upsert, mine.with(|i| i.password = NEW_PW.into()), Some(base_of(&github())), &[ItemField::Password]);
        assert_eq!(adapter(&mock, &dir).push(&edit).await.unwrap_err(), SyncError::NotFound);
        assert!(!args(&mock).iter().any(|a| a.starts_with("edit")));
        assert_wiped(&dir);
    }

    #[tokio::test]
    async fn bws_runs_on_a_config_of_its_own_that_keeps_no_state() {
        let dir = root("bws-config");
        let peek = Arc::new(Peeking::default());
        peek.inner.push_ok("[]");
        peek.inner.push_ok("[]");
        let adapter = BitwardenAdapter::with_runner(peek.clone()).with_appdata_root(dir.clone());
        let req = PullRequest { source_id: "vs_b".into(), secrets: token(TOKEN.into()), ..Default::default() };
        assert!(adapter.pull(&req).await.unwrap().items.is_empty());
        let seen = peek.seen();
        assert_eq!(seen.len(), 2);
        for p in &seen {
            let config = p.bws_config.as_deref().expect("BWS_CONFIG_FILE points at one");
            assert!(config.starts_with("[profiles.default]\nstate_opt_out = \"true\"\nstate_dir = \""), "{config}");
            // As JSON, whose string escapes are the ones `toml_string`
            // writes: `C:\\` there is `C:\`.
            let state = config.lines().find_map(|line| line.strip_prefix("state_dir = ")).unwrap();
            let state: PathBuf = serde_json::from_str(state).unwrap();
            assert!(state.starts_with(&dir) && state != dir, "its state, if any, in the call's own folder: {state:?}");
            for key in INHERITED {
                assert!(p.env_remove.iter().any(|removed| removed == key), "{key} inherited");
            }
        }
        peek.inner.assert_never_in_args(TOKEN);
        assert_wiped(&dir);
    }

    #[test]
    fn a_urls_patch_never_rewrites_or_drops_what_upstream_keeps() {
        let uri = |m: Value, uri: &str| json!({ "match": m, "uri": uri });
        let normal = |url: &str| normalize_url(url).unwrap();
        let merged_uris = |old: Option<&Value>, urls: &[String]| merged_uris(old, urls, UrlsHad::default());
        // An exact rule on a query string: kept as written while Pill holds
        // its normalized form; a url Pill added goes in after.
        let old = json!([uri(json!(3), "https://login.corp.example/sso?tenant=acme")]);
        let merged = merged_uris(Some(&old), &[normal("https://login.corp.example/sso?tenant=acme"), "https://new.example/".into()]);
        assert_eq!(merged, json!([uri(json!(3), "https://login.corp.example/sso?tenant=acme"), uri(Value::Null, "https://new.example/")]));
        // Variants that differ by query alone: every one kept; one Pill
        // dropped goes, all its variants with it.
        let old = json!([uri(Value::Null, "https://a.example/x?one=1"), uri(json!(1), "https://a.example/x?two=2"), uri(Value::Null, "https://b.example/")]);
        let merged = merged_uris(Some(&old), &[normal("https://a.example/x")]);
        assert_eq!(merged, json!([uri(Value::Null, "https://a.example/x?one=1"), uri(json!(1), "https://a.example/x?two=2")]));
        let merged = merged_uris(Some(&old), &[normal("https://b.example/")]);
        assert_eq!(merged, json!([uri(Value::Null, "https://b.example/")]));
        // Longer than Pill keeps: never seen, so never dropped.
        let long = format!("https://c.example/{}", "x".repeat(URL_BYTES_MOST));
        let old = json!([uri(Value::Null, &long), uri(Value::Null, "https://d.example/")]);
        assert_eq!(merged_uris(Some(&old), &[]), json!([uri(Value::Null, &long)]), "the over-long one stays, the one Pill dropped goes");
        // Past the first `URLS_MOST` a pull carries: kept, whatever Pill sent.
        let many: Vec<Value> = (0..=URLS_MOST).map(|n| uri(Value::Null, &format!("https://h{n}.example/"))).collect();
        let held: Vec<String> = (0..URLS_MOST).map(|n| format!("https://h{n}.example/")).collect();
        let merged = merged_uris(Some(&Value::Array(many.clone())), &held);
        assert_eq!(merged, Value::Array(many.clone()), "the 33rd is kept");
        let merged = merged_uris(Some(&Value::Array(many.clone())), &held[1..]);
        assert_eq!(merged.as_array().unwrap().len(), URLS_MOST, "the first dropped, the 33rd still there");
        assert_eq!(merged.as_array().unwrap().last().unwrap()["uri"], json!(format!("https://h{URLS_MOST}.example/")));
        // Nothing upstream: Pill's urls, each once.
        assert_eq!(merged_uris(None, &["https://e.example/".into(), "https://E.example/".into()]), json!([uri(Value::Null, "https://e.example/")]));
    }

    /// #89617: `urls` sent in place of `had`, as the hub does.
    fn uris_pushed(there: &Value, had: &[String], urls: &[String]) -> Value {
        merged_uris(Some(there), urls, UrlsHad { salt: SALT, given: Some(&url_fingerprints(SALT, had)) })
    }

    fn uris(of: &Value) -> Vec<String> {
        of.as_array().unwrap().iter().map(|uri| str_at(uri, "uri").to_owned()).collect()
    }

    /// #89617: one url let go, then another before the next pull: the uris a
    /// pull never carried move up among the first as they go, and stay.
    #[test]
    fn urls_let_go_one_push_after_another_take_none_a_pull_did_not_carry() {
        let all: Vec<String> = (0..URLS_MOST + 2).map(|n| format!("https://h{n}.example/")).collect();
        let mut there: Value = all.iter().map(|url| json!({ "match": 3, "uri": url })).collect();
        let mut held = all[..URLS_MOST].to_vec();
        for gone in 1..=4 {
            let urls = held[1..].to_vec();
            there = uris_pushed(&there, &held, &urls);
            held = urls;
            assert_eq!(uris(&there), all[gone..], "{gone} let go, and nothing else");
        }
        assert!(there.as_array().unwrap().iter().all(|uri| uri["match"] == json!(3)));
    }

    /// #89617: urls added past what a pull carries change places with uris Pill
    /// does not hold, each kept whole; let go before that pull, they go.
    #[test]
    fn urls_added_to_an_oversized_login_are_in_its_next_pull() {
        let all: Vec<String> = (0..URLS_MOST + 2).map(|n| if n < 3 { format!("androidapp://com.example.a{n}") } else { format!("https://h{n}.example/") }).collect();
        let there: Value = all.iter().map(|url| json!({ "match": 1, "uri": url })).collect();
        let had: Vec<String> = urls_kept(&all).collect();
        assert_eq!(had.len(), URLS_MOST - 3, "the premise");
        let urls: Vec<String> = had.iter().cloned().chain(["https://new1.example/".into(), "https://new2.example/".into()]).collect();
        let merged = uris_pushed(&there, &had, &urls);
        let sorted = |mut urls: Vec<String>| {
            urls.sort();
            urls
        };
        assert_eq!(sorted(urls_kept(&uris(&merged)).collect()), sorted(urls.clone()), "every one Pill holds, and no other");
        assert_eq!(merged.as_array().unwrap().len(), all.len() + 2);
        for uri in there.as_array().unwrap() {
            assert!(merged.as_array().unwrap().contains(uri), "{uri} kept, its rule too");
        }
        let after = uris_pushed(&merged, &urls, &had);
        assert_eq!(sorted(uris(&after)), sorted(all));
    }

    /// The same through a push: what it is told Pill had is what it goes by.
    #[tokio::test]
    async fn bw_push_goes_by_the_urls_pill_had() {
        let dir = root("urls-given");
        let id = "11111111-aaaa-4bbb-8ccc-000000000001";
        let with = |urls: &[String]| {
            let mut item = github();
            item["login"]["uris"] = urls.iter().map(|url| json!({ "match": null, "uri": url })).collect();
            item
        };
        // As upstream is once one of 33 was let go: the 33rd among the first.
        let all: Vec<String> = (0..URLS_MOST).map(|n| format!("https://h{n}.example/")).collect();
        let (there, had) = (with(&all), &all[..URLS_MOST - 1]);
        let expected = with(&all[1..]);
        let mock = Arc::new(MockCommandRunner::new());
        logged_in(&mock);
        mock.push_ok(there.to_string());
        mock.push_ok(expected.to_string());
        mock.push_ok("You have logged out.");
        let mine = ExternalItem::new(id, "GitHub").with(|i| i.urls = had[1..].to_vec());
        let req = PushRequest { urls_given: Some(url_fingerprints(&api_key().salt, had)), ..push_req(WritebackOp::Upsert, mine, Some(base_of(&there)), &[ItemField::Urls]) };
        let outcome = adapter(&mock, &dir).push(&req).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { .. }), "{outcome:?}");
        assert!(mock.any_input_contains(&encoded(&expected).unwrap()), "the 33rd still there");
        assert_wiped(&dir);
    }
}
