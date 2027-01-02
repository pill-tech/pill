//! Dashlane, through its official CLI (`dcli`, `@dashlane/cli`), two ways:
//!
//! - **Service device** (`settings.mode = "service_device"`, the default
//!   with a credential): on the hub, 24/7. The source's credential is the
//!   device's keys (`dls_...`, from `dcli devices register`), handed to
//!   `dcli` in `DASHLANE_SERVICE_DEVICE_KEYS` alone, never on its argument
//!   list. Never on a Mac ([`service_device_allowed_on`]): there `dcli`
//!   saves the account's local key in the login keychain, over the owner's
//!   own. Each call is one `dcli` run in a private home of its own (`HOME`,
//!   `APPDATA`): what that isolates is `dcli`'s files (its SQLite vault
//!   copy and settings), made fresh and wiped when the call ends, never the
//!   OS keyring, which no call reads back from a run before it.
//! - **Touch ID** (`settings.mode = "touch_id"`, the default without one):
//!   on the owner's Mac, through the `dcli` they signed in to, unlocked by
//!   its user-presence check. A stray `DASHLANE_SERVICE_DEVICE_KEYS` in the
//!   environment is taken out, so it never signs in as another device.
//!
//! A pull is one `dcli password --output json`; a live fetch is one
//! `dcli password id=<id> --output json`. Neither runs `dcli sync` first:
//! `dcli` syncs by itself before it reads, a fresh private home always and
//! a Mac's copy when it is over an hour old, so a Touch ID source asks the
//! owner once per pull, never twice. Every run has nothing on its standard
//! input, so a `dcli` that would prompt (signed out, locked) fails at once
//! rather than waiting. Its JSON is read from the last line of its output
//! that is one: its logger writes `warn:` and `error:` lines there too.
//! On Linux it takes `dcli` 6.2652.0 or later: 6.2649.1 was packaged
//! without a file it needs and crashes on every command.
//!
//! `dcli` reads a vault and never writes one ("For now accessing your vault
//! is read only", cli.dashlane.com/personal/vault): it has no command to
//! add, change or delete an item. So Dashlane does not write back: a push
//! is refused as [`SyncError::ReadOnly`], never faked.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use zeroize::{Zeroize, Zeroizing};

use super::private_home::PrivateHome;
use crate::cli::{CliError, CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

/// The CLI.
pub const DCLI: &str = "dcli";
/// Where `dcli` reads a service device's keys.
pub const KEYS_ENV: &str = "DASHLANE_SERVICE_DEVICE_KEYS";
/// The setting naming the way a source signs in.
pub const MODE_SETTING: &str = "mode";
pub const MODE_SERVICE_DEVICE: &str = "service_device";
pub const MODE_TOUCH_ID: &str = "touch_id";
/// A probe's run at most: a signed-out `dcli` may ask for an email.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// A sync or a read at most: Touch ID waits on a person.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(120);
/// The JSON keys a credential's keys may come under, read in order.
const KEYS_FIELDS: [&str; 5] = ["service_device_keys", "service_device_key", "device_keys", "token", "keys"];
/// An item id's most, in bytes (Dashlane's are a braced UUID).
const ID_MOST: usize = 128;

/// Dashlane's adapter: a runner for `dcli` (the system's, or a test's).
#[derive(Clone)]
pub struct DashlaneAdapter {
    runner: Arc<dyn CommandRunner>,
    /// `std::env::consts::OS` of where it runs (a test names another).
    os: &'static str,
}

impl Default for DashlaneAdapter {
    fn default() -> DashlaneAdapter {
        // The system's runner as it comes, so the hub's master key is never
        // in a child's environment (`cli::PILL_SECRET_ENV`).
        DashlaneAdapter { runner: Arc::new(SystemCommandRunner::default()), os: std::env::consts::OS }
    }
}

impl std::fmt::Debug for DashlaneAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DashlaneAdapter").finish_non_exhaustive()
    }
}

/// How a call signs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashlaneMode {
    /// A service device's keys, in the environment of a private home.
    ServiceDevice,
    /// The local `dcli`'s signed-in account, unlocked by Touch ID.
    TouchId,
}

/// One call's sign-in: the keys (service device alone) and the private
/// home its runs share, wiped when the call ends.
struct Session {
    keys: Option<Zeroizing<String>>,
    home: Option<PrivateHome>,
}

/// The keys out of a source's credential: the keys themselves
/// (`dls_<access key>_<payload>`, as `dcli devices register` prints them),
/// or a JSON object holding them under the first of `service_device_keys`,
/// `service_device_key`, `device_keys`, `token` or `keys`. Anything not of
/// that shape is refused as a bad credential before `dcli` is run.
pub fn parse_keys(credential: &str) -> Result<Zeroizing<String>, SyncError> {
    let text = credential.trim();
    let keys = if text.starts_with('{') {
        let mut value: serde_json::Value = serde_json::from_str(text).map_err(|_| SyncError::BadCredential)?;
        let found = value.as_object_mut().and_then(|object| {
            KEYS_FIELDS.iter().find_map(|field| match object.get_mut(*field) {
                Some(serde_json::Value::String(keys)) if !keys.trim().is_empty() => Some(Zeroizing::new(std::mem::take(keys))),
                _ => None,
            })
        });
        wipe_json(&mut value);
        found.ok_or(SyncError::BadCredential)?
    } else {
        Zeroizing::new(text.to_owned())
    };
    let keys = Zeroizing::new(keys.trim().to_owned());
    if !keys_shaped(&keys) {
        return Err(SyncError::BadCredential);
    }
    Ok(keys)
}

/// Whether `keys` are shaped as a service device's: `dls_`, an access key,
/// `_`, a payload, neither empty, nothing on another line or spaced.
fn keys_shaped(keys: &str) -> bool {
    if keys.chars().any(char::is_whitespace) {
        return false;
    }
    let Some(rest) = keys.strip_prefix("dls_") else { return false };
    rest.split_once('_').is_some_and(|(access, payload)| !access.is_empty() && !payload.is_empty())
}

/// Whether a service device may run on `os`: never on a Mac, where `dcli`
/// keeps the account's local key in the login keychain (`dashlane-cli`), so
/// a service device's run would write over the owner's own `dcli` key for
/// the same account. A service device runs on the hub, on Linux.
pub fn service_device_allowed_on(os: &str) -> Result<(), SyncError> {
    if os == "macos" {
        return Err(SyncError::Invalid("service_device_unsupported_on_macos".into()));
    }
    Ok(())
}

/// Every string in a JSON value wiped (what a credential's object held
/// beside the keys).
fn wipe_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => text.zeroize(),
        serde_json::Value::Array(items) => items.iter_mut().for_each(wipe_json),
        serde_json::Value::Object(object) => object.values_mut().for_each(wipe_json),
        _ => {}
    }
}

/// The mode a call runs in: `settings.mode` when it names one, else a
/// service device with a credential and Touch ID without.
pub fn mode_of(settings: &BTreeMap<String, String>, secrets: &SourceSecrets) -> Result<DashlaneMode, SyncError> {
    match settings.get(MODE_SETTING).map(|mode| mode.trim()) {
        Some(MODE_SERVICE_DEVICE) => Ok(DashlaneMode::ServiceDevice),
        Some(MODE_TOUCH_ID) => Ok(DashlaneMode::TouchId),
        Some("") | None => Ok(if secrets.credential.as_ref().is_some_and(|c| !c.trim().is_empty()) { DashlaneMode::ServiceDevice } else { DashlaneMode::TouchId }),
        Some(_) => Err(SyncError::Invalid("`mode` is service_device or touch_id".into())),
    }
}

impl Session {
    fn open(settings: &BTreeMap<String, String>, secrets: &SourceSecrets, os: &str) -> Result<Session, SyncError> {
        match mode_of(settings, secrets)? {
            DashlaneMode::ServiceDevice => {
                service_device_allowed_on(os)?;
                let credential = secrets.credential.as_ref().ok_or_else(|| SyncError::Invalid("a service device needs its keys".into()))?;
                let keys = parse_keys(credential)?;
                Ok(Session { keys: Some(keys), home: Some(PrivateHome::new(&std::env::temp_dir(), "pill-dcli").map_err(|_| SyncError::Provider("private_home_failed".into()))?) })
            }
            // A credential sent with Touch ID is never used.
            DashlaneMode::TouchId => Ok(Session { keys: None, home: None }),
        }
    }

    /// `dcli` with `args`, signed in as this session is: never a key on
    /// the argument list, never anything on its input.
    fn spec<I, S>(&self, args: I, timeout: Duration) -> CliSpec
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut spec = CliSpec::new(DCLI, args).timeout(timeout);
        match (&self.keys, &self.home) {
            (Some(keys), Some(home)) => {
                let home = home.path.to_string_lossy().into_owned();
                spec = spec.env(KEYS_ENV, keys.clone());
                // `dcli` keeps its vault under `$APPDATA` (read first on
                // every OS) or `$HOME`: both the private home.
                for var in ["HOME", "APPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
                    spec = spec.env(var, Zeroizing::new(home.clone()));
                }
            }
            _ => spec = spec.env_remove(KEYS_ENV),
        }
        spec
    }
}

/// What a failed `dcli` run means, by what it said: its keys refused, it
/// locked or signed out (or asking a person), or a plain failure. Its text
/// never comes back.
///
/// What it warns of is not why it failed: with no OS keychain, `dcli` warns
/// that the master password will be asked for again on every run, whatever
/// then fails. So its `warn:` lines are read only where it said nothing else.
pub fn classify_failure(out: &CliOutput) -> SyncError {
    let printed = Zeroizing::new(format!("{}\n{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout)));
    let all = Zeroizing::new(without_colours(&printed).to_lowercase());
    let errors = Zeroizing::new(all.lines().filter(|line| !line.trim_start().starts_with("warn:")).collect::<Vec<_>>().join("\n"));
    let said = if errors.trim().is_empty() { all } else { errors };
    // `Device credentials has a wrong format` is dcli's own refusal of keys.
    const BAD_CREDENTIAL: [&str; 13] = ["error during authentication", "wrong format", "service device key", "service device keys", "device_keys", "invalid_authentication", "invalid authentication", "unknown_device", "device not found", "deactivated", "revoked", "unauthorized", "invalid credentials"];
    const NETWORK: [&str; 5] = ["enotfound", "econnrefused", "etimedout", "econnreset", "network"];
    // No `keychain`: dcli warns of an unreachable keychain on runs that
    // fail for other reasons.
    const LOCKED: [&str; 12] = ["user presence", "touch id", "biometric", "biometrics", "locked", "master password", "not logged in", "no device registered", "please enter your email", "force closed the prompt", "login required", "sign in"];
    let any = |needles: &[&str]| needles.iter().any(|needle| has_phrase(&said, needle));
    if any(&BAD_CREDENTIAL[..]) {
        SyncError::BadCredential
    } else if any(&NETWORK[..]) {
        SyncError::Provider("dcli_network".into())
    } else if any(&LOCKED[..]) {
        SyncError::Locked
    } else {
        SyncError::Provider("dcli_failed".into())
    }
}

/// `text` without its terminal colours (`ESC [ … m`): `dcli` colours its
/// `warn:` and `error:` even where no terminal reads them.
fn without_colours(text: &str) -> Zeroizing<String> {
    let mut plain = Zeroizing::new(String::with_capacity(text.len()));
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            plain.push(c);
        }
    }
    plain
}

/// Whether `needle` is in `text` as whole words: no letter, digit or `_`
/// right before or after it (`locked`, never `unlocked` or `blocked`).
fn has_phrase(text: &str, needle: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(needle).any(|(at, _)| !text[..at].chars().next_back().is_some_and(word) && !text[at + needle.len()..].chars().next().is_some_and(word))
}

/// The JSON array `dcli` printed: the last line of its output that is one
/// (its logger writes `warn:` and `error:` lines to standard output too).
/// Output with none, or that is no text, is unreadable: never an empty
/// vault, which `dcli` prints as `[]`.
fn json_array_line(out: &CliOutput) -> Result<&str, SyncError> {
    let unreadable = || SyncError::Provider("unreadable_output".into());
    let text = out.stdout_str().ok_or_else(unreadable)?;
    text.lines().rev().map(str::trim).find(|line| line.starts_with('[')).ok_or_else(unreadable)
}

/// One credential as `dcli password --output json` prints it: each value
/// a string, any left out. Its secret fields are wiped when it goes.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DashlaneCredential {
    id: Option<String>,
    title: Option<String>,
    email: Option<String>,
    login: Option<String>,
    secondary_login: Option<String>,
    password: Option<String>,
    url: Option<String>,
    note: Option<String>,
    category: Option<String>,
    otp_secret: Option<String>,
    otp_url: Option<String>,
    last_backup_time: Option<String>,
    modification_datetime: Option<String>,
}

impl Drop for DashlaneCredential {
    fn drop(&mut self) {
        for field in [&mut self.email, &mut self.login, &mut self.secondary_login, &mut self.password, &mut self.note, &mut self.otp_secret, &mut self.otp_url] {
            if let Some(value) = field.as_mut() {
                value.zeroize();
            }
        }
    }
}

fn filled(field: &Option<String>) -> Option<&str> {
    field.as_deref().map(str::trim).filter(|value| !value.is_empty())
}

/// Seconds since the epoch (as `dcli` prints a time) in milliseconds;
/// a time already in milliseconds kept.
fn millis(value: Option<&str>) -> Option<pill_proto::Millis> {
    let n: i64 = value?.trim().parse().ok()?;
    if n <= 0 {
        return None;
    }
    Some(if n < 100_000_000_000 { n.saturating_mul(1000) } else { n })
}

/// Percent-encoded for an `otpauth://` URI's label or query.
fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A TOTP key as an `otpauth://` URI: an `otpUrl` (or a secret that is
/// one already) as it is, else a base32 secret (spaces and dashes left out,
/// upper case) under `issuer` and `account`. None for anything else.
pub fn totp_uri(otp_url: Option<&str>, otp_secret: Option<&str>, issuer: &str, account: &str) -> Option<String> {
    let is_uri = |value: &str| value.get(..10).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://"));
    if let Some(url) = otp_url.map(str::trim).filter(|url| is_uri(url)) {
        return Some(url.to_owned());
    }
    let secret = otp_secret.map(str::trim).filter(|secret| !secret.is_empty())?;
    if is_uri(secret) {
        return Some(secret.to_owned());
    }
    let mut clean = Zeroizing::new(secret.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>());
    clean.make_ascii_uppercase();
    let unpadded = clean.trim_end_matches('=').len();
    clean.truncate(unpadded);
    if clean.is_empty() || !clean.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)) {
        return None;
    }
    let issuer = issuer.trim();
    let account = account.trim();
    let label = match (issuer.is_empty(), account.is_empty()) {
        (false, false) => format!("{}:{}", percent(issuer), percent(account)),
        (false, true) => percent(issuer),
        (true, false) => percent(account),
        (true, true) => "Dashlane".to_owned(),
    };
    let mut uri = format!("otpauth://totp/{label}?secret={}", clean.as_str());
    if !issuer.is_empty() {
        uri.push_str("&issuer=");
        uri.push_str(&percent(issuer));
    }
    Some(uri)
}

/// A url as kept: a bare host read as `https://`.
fn url_of(url: &str) -> String {
    let url = url.trim();
    if url.contains("://") {
        url.to_owned()
    } else {
        format!("https://{url}")
    }
}

impl DashlaneCredential {
    /// Normalized, its revision its keyed fingerprint under `salt`. None
    /// without an id.
    fn to_item(&self, salt: &[u8]) -> Option<ExternalItem> {
        let id = filled(&self.id)?;
        let urls: Vec<String> = filled(&self.url).map(url_of).into_iter().collect();
        let host = urls.first().and_then(|url| host_of(url));
        let label = filled(&self.title).map(str::to_owned).or_else(|| host.clone()).unwrap_or_else(|| "Dashlane login".to_owned());
        let username = filled(&self.login).or_else(|| filled(&self.email)).or_else(|| filled(&self.secondary_login)).unwrap_or_default().to_owned();
        let issuer = filled(&self.title).map(str::to_owned).or(host).unwrap_or_default();
        let mut item = ExternalItem::new(id, label);
        item.kind = pill_proto::vault::SecretKind::Password;
        item.username = username;
        item.password = self.password.clone().unwrap_or_default();
        item.urls = urls;
        item.totp_uri = totp_uri(self.otp_url.as_deref(), self.otp_secret.as_deref(), &issuer, &item.username);
        item.notes = filled(&self.note).map(|_| self.note.clone().unwrap_or_default());
        item.vault = filled(&self.category).map(str::to_owned);
        item.external_updated_at = millis(filled(&self.modification_datetime)).or_else(|| millis(filled(&self.last_backup_time)));
        item.external_hash = item_hash(salt, &item);
        Some(item)
    }
}

/// Whether `id` may go on `dcli`'s argument list as a filter: one short
/// token of a braced UUID's characters.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= ID_MOST && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'{' | b'}' | b'-' | b'_'))
}

impl DashlaneAdapter {
    /// With `runner` running `dcli` (a test's [`crate::cli::MockCommandRunner`]).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> DashlaneAdapter {
        DashlaneAdapter { runner, os: std::env::consts::OS }
    }

    /// As if it ran on `os` (a test's).
    #[cfg(test)]
    fn on_os(mut self, os: &'static str) -> DashlaneAdapter {
        self.os = os;
        self
    }

    /// `spec` run: a failure read as what it means.
    async fn run_ok(&self, spec: &CliSpec) -> Result<CliOutput, SyncError> {
        let out = self.runner.run(spec).await.map_err(SyncError::from)?;
        if !out.success() {
            return Err(classify_failure(&out));
        }
        if out.truncated {
            return Err(SyncError::Provider("output_too_large".into()));
        }
        Ok(out)
    }

    /// `dcli password <filters> --output json`, read: every credential it
    /// printed.
    async fn credentials(&self, session: &Session, filters: &[String]) -> Result<Vec<DashlaneCredential>, SyncError> {
        let mut args: Vec<String> = vec!["password".into()];
        args.extend(filters.iter().cloned());
        args.extend(["--output".into(), "json".into()]);
        let out = self.run_ok(&session.spec(args, RUN_TIMEOUT)).await?;
        serde_json::from_str(json_array_line(&out)?).map_err(|_| SyncError::Provider("unreadable_output".into()))
    }

    /// Signed in on this machine, by `dcli status` (which never asks), or
    /// by `dcli accounts whoami` where `dcli` is older than `status`.
    async fn probe_machine(&self) -> (ProbeState, &'static str) {
        let session = Session { keys: None, home: None };
        match self.runner.run(&session.spec(["status"], PROBE_TIMEOUT)).await {
            Ok(out) if out.success() => {
                let said = String::from_utf8_lossy(&out.stdout).to_lowercase();
                let line = |key: &str| said.lines().find_map(|line| line.trim().strip_prefix(key).map(|rest| rest.trim().starts_with("yes")));
                match (line("logged in:"), line("locked:")) {
                    (Some(false), _) => return (ProbeState::Locked, "signed_out"),
                    (Some(true), Some(true)) => return (ProbeState::Locked, "locked"),
                    (Some(true), _) => return (ProbeState::Ready, "signed_in"),
                    _ => {}
                }
            }
            Err(CliError::TimedOut) => return (ProbeState::Locked, "locked"),
            Err(CliError::NotFound(_)) => return (ProbeState::Missing, "dcli_missing"),
            _ => {}
        }
        match self.runner.run(&session.spec(["accounts", "whoami"], PROBE_TIMEOUT)).await {
            Ok(out) if out.success() && out.stdout_str().is_some_and(|said| said.contains('@')) => (ProbeState::Ready, "signed_in"),
            Err(CliError::NotFound(_)) => (ProbeState::Missing, "dcli_missing"),
            // Nothing on its input, so a prompt fails at once: a run past its
            // time is a Touch ID dialog waiting on the owner.
            Err(CliError::TimedOut) => (ProbeState::Locked, "locked"),
            // Asking for an email or a master password: not signed in.
            Ok(_) => (ProbeState::Locked, "signed_out"),
            Err(_) => (ProbeState::Unavailable, "dcli_failed"),
        }
    }
}

#[async_trait]
impl VaultSyncAdapter for DashlaneAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::Dashlane
    }

    fn capabilities(&self) -> ProviderCapabilities {
        // `dcli` reads alone: no write-back (module docs).
        ProviderCapabilities { supports_writeback: false, supports_jit: true, supports_hub_cloud: true, supports_machine_local: true, default_locality: SyncLocality::Hub }
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        let caps = self.capabilities();
        let found = |state: ProbeState, detail: &str| ProviderProbe { provider: VaultProvider::Dashlane, state, detail: Some(detail.to_owned()), supports_writeback: caps.supports_writeback, node: None };
        if !ctx.on_hub && ctx.in_sandbox {
            return found(ProbeState::Unavailable, "sandbox");
        }
        if self.runner.which(DCLI).is_none() {
            return found(ProbeState::Missing, "dcli_missing");
        }
        if ctx.on_hub {
            // A hub runs a service device alone, never on a Mac (it would
            // write over the owner's own `dcli` key): said so here, never
            // `ready` only to fail its first pull (VS-1R3).
            if service_device_allowed_on(self.os).is_err() {
                return found(ProbeState::Unavailable, "service_device_unsupported_on_macos");
            }
            // The keys are the source's, checked on its first pull.
            return found(ProbeState::Ready, "service_device_key_ready");
        }
        let (state, detail) = self.probe_machine().await;
        found(state, detail)
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let session = Session::open(&req.settings, &req.secrets, self.os)?;
        // One run: `dcli password` syncs by itself first (module docs).
        let credentials = self.credentials(&session, &[]).await?;
        let items = credentials.iter().filter_map(|credential| credential.to_item(&req.secrets.salt)).filter(|item| scope_takes(&req.scope, item)).collect();
        drop(session);
        // `dcli` reads every item each time: whatever is missing was deleted.
        Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() })
    }

    async fn push(&self, _req: &PushRequest) -> Result<PushOutcome, SyncError> {
        Err(SyncError::ReadOnly)
    }

    async fn jit_fetch(&self, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let id = req.external_id.trim();
        if !id_ok(id) {
            return Err(SyncError::Invalid("`external_id` is no Dashlane id".into()));
        }
        let session = Session::open(&req.settings, &req.secrets, self.os)?;
        let credentials = self.credentials(&session, &[format!("id={id}")]).await?;
        // `dcli`'s filter matches within a value: only the very id is taken.
        credentials.iter().filter(|credential| filled(&credential.id) == Some(id)).find_map(|credential| credential.to_item(&req.secrets.salt)).map(Zeroizing::new).ok_or(SyncError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::cli::MockCommandRunner;

    const KEYS: &str = "dls_0123456789abcdef_payloadPAYLOADpayload";
    const PASSWORD: &str = "hunter2-correct-horse";
    const OTP: &str = "JBSW Y3DP EHPK 3PXP";
    /// What dcli says of keys it cannot read (`src/errors.ts`).
    const WRONG_FORMAT: &str = "error: Device credentials has a wrong format";

    /// An adapter on the hub's OS (Linux), as service devices run.
    fn adapter(mock: &Arc<MockCommandRunner>) -> DashlaneAdapter {
        DashlaneAdapter::with_runner(mock.clone()).on_os("linux")
    }

    fn secrets(credential: Option<&str>) -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(b"source-salt".to_vec()), credential: credential.map(|c| Zeroizing::new(c.to_owned())) }
    }

    fn settings(mode: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(MODE_SETTING.to_owned(), mode.to_owned())])
    }

    fn vault_json() -> String {
        serde_json::json!([
            {
                "id": "{AAAA-1111}", "title": "GitHub", "login": "octo", "email": "octo@example.com", "password": PASSWORD,
                "url": "https://github.com/login", "otpSecret": OTP, "note": "recovery codes in safe", "category": "Work",
                "lastBackupTime": "1766000000", "modificationDatetime": "1766000100", "status": "ACCOUNT_VERIFIED", "strength": "80"
            },
            { "id": "{BBBB-2222}", "title": "", "email": "me@example.com", "password": "pw2", "url": "news.example.org", "lastBackupTime": "1766000200" },
            { "id": "{CCCC-3333}", "title": "Bank", "secondaryLogin": "acct-7", "password": "pw3", "url": "https://bank.example", "otpUrl": "otpauth://totp/Bank:acct-7?secret=GEZDGNBV&issuer=Bank" },
            { "title": "No id", "password": "pw4" }
        ])
        .to_string()
    }

    fn pull_req(mode: Option<&str>, credential: Option<&str>) -> PullRequest {
        PullRequest { source_id: "vs_dl".into(), secrets: secrets(credential), settings: mode.map(settings).unwrap_or_default(), ..Default::default() }
    }

    fn failed(said: &str) -> Result<CliOutput, CliError> {
        Ok(CliOutput { status: 1, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(said.as_bytes().to_vec()), truncated: false })
    }

    fn password_json() -> Vec<String> {
        vec!["password".to_owned(), "--output".to_owned(), "json".to_owned()]
    }

    #[test]
    fn the_default_runs_the_system_cli_and_says_what_dashlane_can_do() {
        let adapter = DashlaneAdapter::default();
        assert_eq!(adapter.provider(), VaultProvider::Dashlane);
        assert_eq!(adapter.os, std::env::consts::OS);
        let caps = adapter.capabilities();
        assert!(caps.supports_jit && caps.supports_hub_cloud && caps.supports_machine_local);
        assert!(!caps.supports_writeback, "dcli has no command that writes");
        assert_eq!(caps.default_locality, SyncLocality::Hub);
        assert!(!format!("{adapter:?}").is_empty());
    }

    #[tokio::test]
    async fn probe_on_the_hub_a_machine_and_a_sandbox() {
        let hub = ProbeContext { on_hub: true, ..Default::default() };
        let machine = ProbeContext { os: "macos".into(), ..Default::default() };
        let sandbox = ProbeContext { in_sandbox: true, ..Default::default() };

        let missing = Arc::new(MockCommandRunner::new());
        for ctx in [&hub, &machine] {
            let probed = adapter(&missing).probe(ctx).await;
            assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Missing, Some("dcli_missing")));
        }
        assert_eq!(adapter(&missing).probe(&sandbox).await.state, ProbeState::Unavailable);
        assert!(missing.runs().is_empty());

        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        let probed = adapter(&mock).on_os("linux").probe(&hub).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Ready, Some("service_device_key_ready")));
        // A hub on a Mac never runs a service device: never told ready.
        let probed = adapter(&mock).on_os("macos").probe(&hub).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Unavailable, Some("service_device_unsupported_on_macos")));
        assert!(mock.runs().is_empty(), "the hub runs nothing to probe");

        mock.push_ok("Logged in: Yes\nLogin: owner@example.com\nLocked: No\n");
        let probed = adapter(&mock).probe(&machine).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Ready, Some("signed_in")));
        assert!(!format!("{probed:?}").contains("owner@example.com"), "never the account");
        mock.push_ok("Logged in: Yes\nLogin: owner@example.com\nLocked: Yes\n");
        assert_eq!(adapter(&mock).probe(&machine).await.state, ProbeState::Locked);
        mock.push_ok("Logged in: No\n");
        assert_eq!(adapter(&mock).probe(&machine).await.detail.as_deref(), Some("signed_out"));
        assert!(mock.runs().iter().all(|run| run.args == ["status"] && run.env_keys.is_empty()));

        // A `dcli` older than `status`: `accounts whoami`, bounded.
        let old = Arc::new(MockCommandRunner::new().installed(DCLI));
        old.push(failed("error: unknown command 'status'"));
        old.push_ok("owner@example.com\n");
        assert_eq!(adapter(&old).probe(&machine).await.state, ProbeState::Ready);
        old.push(failed("error: unknown command 'status'"));
        old.push(Err(CliError::TimedOut));
        let probed = adapter(&old).probe(&machine).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Locked, Some("locked")), "past its time: a Touch ID dialog waiting");
        old.push(failed("error: unknown command 'status'"));
        old.push(failed("error: No device registered in the database"));
        let probed = adapter(&old).probe(&machine).await;
        assert_eq!((probed.state, probed.detail.as_deref()), (ProbeState::Locked, Some("signed_out")));
        assert_eq!(old.runs()[1].args, ["accounts", "whoami"]);
    }

    #[test]
    fn a_service_device_runs_with_its_keys_in_a_private_home_and_touch_id_without() {
        let session = Session::open(&settings(MODE_SERVICE_DEVICE), &secrets(Some(KEYS)), "linux").unwrap();
        let home = session.home.as_ref().unwrap().path.clone();
        assert!(home.is_dir());
        let spec = session.spec(password_json(), RUN_TIMEOUT);
        assert_eq!(spec.args, password_json());
        assert!(spec.stdin.is_none(), "nothing on its input: a prompt fails at once");
        let env: BTreeMap<&str, &str> = spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(env[KEYS_ENV], KEYS);
        for var in ["HOME", "APPDATA", "XDG_DATA_HOME"] {
            assert_eq!(env[var], home.to_string_lossy());
        }
        assert!(!format!("{spec:?}").contains(KEYS));
        drop(spec);
        drop(session);
        assert!(!home.exists(), "the private home goes with the call");

        // Touch ID: never the keys, a stray one taken out.
        let session = Session::open(&settings(MODE_TOUCH_ID), &secrets(Some(KEYS)), "macos").unwrap();
        let spec = session.spec(password_json(), RUN_TIMEOUT);
        assert!(spec.env.is_empty() && spec.env_remove == [KEYS_ENV]);
        assert!(session.home.is_none());

        // The mode by default: by whether there is a credential.
        assert_eq!(mode_of(&BTreeMap::new(), &secrets(Some(KEYS))).unwrap(), DashlaneMode::ServiceDevice);
        assert_eq!(mode_of(&BTreeMap::new(), &secrets(None)).unwrap(), DashlaneMode::TouchId);
        assert!(matches!(mode_of(&settings("cloud"), &secrets(None)), Err(SyncError::Invalid(_))));
        assert!(matches!(Session::open(&settings(MODE_SERVICE_DEVICE), &secrets(None), "linux"), Err(SyncError::Invalid(_))));
    }

    #[test]
    fn a_service_device_never_runs_on_a_mac() {
        let refused = SyncError::Invalid("service_device_unsupported_on_macos".into());
        assert_eq!(service_device_allowed_on("macos").unwrap_err(), refused);
        for os in ["linux", "windows", "freebsd"] {
            assert!(service_device_allowed_on(os).is_ok(), "{os}");
        }
        for mode in [settings(MODE_SERVICE_DEVICE), BTreeMap::new()] {
            assert!(matches!(Session::open(&mode, &secrets(Some(KEYS)), "macos"), Err(err) if err == refused), "by its mode or by default");
        }
    }

    #[tokio::test]
    async fn a_service_device_on_a_mac_is_refused_before_anything_runs() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        let mac = DashlaneAdapter::with_runner(mock.clone()).on_os("macos");
        let err = mac.pull(&pull_req(Some(MODE_SERVICE_DEVICE), Some(KEYS))).await.unwrap_err();
        assert_eq!(err, SyncError::Invalid("service_device_unsupported_on_macos".into()));
        assert_eq!(err.code(), "invalid");
        let fetch = JitFetchRequest { source_id: "vs_dl".into(), external_id: "{AAAA-1111}".into(), vault: None, secrets: secrets(Some(KEYS)), settings: BTreeMap::new() };
        assert!(matches!(mac.jit_fetch(&fetch).await, Err(SyncError::Invalid(_))));
        assert!(mock.runs().is_empty(), "no run, so the owner's keychain is never touched");
        // Touch ID on the same Mac still runs.
        mock.push_ok("[]");
        assert!(mac.pull(&pull_req(Some(MODE_TOUCH_ID), None)).await.unwrap().complete);
    }

    #[test]
    fn keys_are_read_bare_or_from_json_and_must_be_shaped() {
        for credential in [
            KEYS.to_owned(),
            format!("  {KEYS}\n"),
            format!(r#"{{"service_device_keys":"{KEYS}"}}"#),
            format!(r#"{{"service_device_key":"{KEYS}"}}"#),
            format!(r#"{{"device_keys":"{KEYS}"}}"#),
            format!(r#"{{"token":"{KEYS}","note":"x"}}"#),
            format!(r#"{{"keys":"{KEYS}"}}"#),
        ] {
            assert_eq!(parse_keys(&credential).unwrap().as_str(), KEYS, "{credential}");
        }
        assert_eq!(parse_keys("dls_a_b_c").unwrap().as_str(), "dls_a_b_c", "a payload may hold `_`");
        for bad in ["", "   ", "dls_a dls_b", "{}", r#"{"token":""}"#, r#"{"token":42}"#, "{not json", "dlsdk_abc_def", "dls_", "dls_access", "dls__payload", "dls_access_", "plain-token", r#"{"token":"not-dls"}"#] {
            assert_eq!(parse_keys(bad).unwrap_err(), SyncError::BadCredential, "{bad}");
        }
    }

    #[tokio::test]
    async fn misshapen_keys_are_a_bad_credential_and_never_run() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        for credential in ["dlsdk_abc", "dls_onlyaccess", r#"{"token":"abc"}"#] {
            let err = adapter(&mock).pull(&pull_req(Some(MODE_SERVICE_DEVICE), Some(credential))).await.unwrap_err();
            assert_eq!(err.code(), "bad_credential", "{credential}");
        }
        assert!(mock.runs().is_empty());
    }

    #[tokio::test]
    async fn a_live_fetch_pull_carries_no_value() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        let req = pull_req(Some(MODE_SERVICE_DEVICE), Some(KEYS));
        mock.push_ok(vault_json());
        let mirrored = adapter(&mock).pull(&req).await.unwrap();
        mock.push_ok(vault_json());
        assert_live_pull_carries_no_value(adapter(&mock), req, &mirrored, &[PASSWORD, "pw2", "pw3", "JBSWY3DPEHPK3PXP", "GEZDGNBV", "recovery codes in safe"]).await;
    }

    #[tokio::test]
    async fn a_service_device_pull_is_one_run_and_normalizes() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        mock.push_ok(vault_json());
        let batch = adapter(&mock).pull(&pull_req(Some(MODE_SERVICE_DEVICE), Some(KEYS))).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.items.len(), 3, "an item with no id is left out");

        let github = &batch.items[0];
        assert_eq!((github.external_id.as_str(), github.label.as_str(), github.username.as_str(), github.password.as_str()), ("{AAAA-1111}", "GitHub", "octo", PASSWORD));
        assert_eq!(github.urls, ["https://github.com/login"]);
        assert_eq!(github.totp_uri.as_deref(), Some("otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"));
        assert_eq!(github.notes.as_deref(), Some("recovery codes in safe"));
        assert_eq!(github.vault.as_deref(), Some("Work"));
        assert_eq!(github.external_updated_at, Some(1_766_000_100_000), "its modification, over its backup");
        assert_eq!(github.kind, pill_proto::vault::SecretKind::Password);
        assert_eq!(github.external_hash, item_hash(b"source-salt", github));

        let news = &batch.items[1];
        assert_eq!((news.label.as_str(), news.username.as_str()), ("news.example.org", "me@example.com"), "a host for a label, the email for a login");
        assert_eq!(news.urls, ["https://news.example.org"]);
        assert_eq!((news.totp_uri.as_deref(), news.notes.as_deref(), news.external_updated_at), (None, None, Some(1_766_000_200_000)));

        let bank = &batch.items[2];
        assert_eq!(bank.username, "acct-7");
        assert_eq!(bank.totp_uri.as_deref(), Some("otpauth://totp/Bank:acct-7?secret=GEZDGNBV&issuer=Bank"), "an otpUrl as it is");

        let runs = mock.runs();
        assert_eq!(runs.iter().map(|run| run.args.clone()).collect::<Vec<_>>(), [password_json()], "one run: no `dcli sync` first");
        assert!(runs.iter().all(|run| run.env_keys.contains(&KEYS_ENV.to_owned()) && run.env_keys.contains(&"HOME".to_owned()) && run.stdin_bytes.is_none()));
        mock.assert_never_in_args(KEYS);
        mock.assert_never_in_args(PASSWORD);
        assert!(!format!("{batch:?}").contains(PASSWORD), "an item never prints a value");
    }

    #[tokio::test]
    async fn a_touch_id_pull_is_one_run_never_sends_keys_and_takes_only_its_scope() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        let mac = DashlaneAdapter::with_runner(mock.clone()).on_os("macos");
        mock.push_ok(vault_json());
        let mut req = pull_req(Some(MODE_TOUCH_ID), None);
        req.scope = VaultSourceScope { allow_domains: vec!["github.com".into()], ..Default::default() };
        let batch = mac.pull(&req).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.external_id.as_str()).collect::<Vec<_>>(), ["{AAAA-1111}"]);
        assert_eq!(mock.runs().len(), 1, "one Touch ID prompt per pull, not two");
        assert!(mock.runs().iter().all(|run| run.env_keys.is_empty() && run.args == password_json()));

        mock.push_ok(vault_json());
        req.scope = VaultSourceScope { vaults: vec!["work".into()], ..Default::default() };
        assert_eq!(mac.pull(&req).await.unwrap().items.len(), 1);

        mock.push_ok("[]");
        let batch = mac.pull(&pull_req(None, None)).await.unwrap();
        assert!(batch.items.is_empty() && batch.complete, "only `[]` is an empty vault");
    }

    #[tokio::test]
    async fn json_is_read_past_dclis_own_log_lines() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        mock.push_ok(format!("warn: Unable to reach OS keychain, the local key is kept in memory\n{}\r\n", vault_json()));
        let batch = adapter(&mock).pull(&pull_req(None, Some(KEYS))).await.unwrap();
        assert_eq!(batch.items.len(), 3);
        mock.push_ok(format!("warn: first\n{}\nwarn: after\n", vault_json()));
        assert_eq!(adapter(&mock).pull(&pull_req(None, Some(KEYS))).await.unwrap().items.len(), 3, "the last line that is an array, wherever it falls");
    }

    #[tokio::test]
    async fn empty_or_unreadable_output_is_never_an_empty_vault() {
        let unreadable = SyncError::Provider("unreadable_output".into());
        for stdout in [b"".to_vec(), b"\n  \n".to_vec(), b"warn: something odd\n".to_vec(), vec![0xff, 0xfe, b'[', b']'], format!("[{{\"id\":\"x\",\"password\":\"{PASSWORD}\"").into_bytes()] {
            let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
            mock.push_ok(stdout.clone());
            assert_eq!(adapter(&mock).pull(&pull_req(None, Some(KEYS))).await.unwrap_err(), unreadable, "{stdout:?}");
            mock.push_ok(stdout);
            let fetch = JitFetchRequest { source_id: "vs_dl".into(), external_id: "{AAAA-1111}".into(), vault: None, secrets: secrets(Some(KEYS)), settings: BTreeMap::new() };
            assert_eq!(adapter(&mock).jit_fetch(&fetch).await.unwrap_err(), unreadable, "never taken for not found");
        }
    }

    #[tokio::test]
    async fn failures_map_to_fixed_codes_with_no_text() {
        let cases: Vec<(Result<CliOutput, CliError>, SyncError)> = vec![
            (failed(WRONG_FORMAT), SyncError::BadCredential),
            (failed("error: User presence verification failed: Touch ID was cancelled"), SyncError::Locked),
            (failed("error: No device registered in the database"), SyncError::Locked),
            (failed("? Please enter your email address: User force closed the prompt"), SyncError::Locked),
            (failed("error: getaddrinfo ENOTFOUND api.dashlane.com"), SyncError::Provider("dcli_network".into())),
            (failed("warn: Unable to reach OS keychain\nerror: getaddrinfo ENOTFOUND api.dashlane.com"), SyncError::Provider("dcli_network".into())),
            (failed("something odd happened: s3cr3t"), SyncError::Provider("dcli_failed".into())),
            (Err(CliError::TimedOut), SyncError::TimedOut),
        ];
        for (answer, want) in cases {
            let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
            mock.push(answer);
            let err = adapter(&mock).pull(&pull_req(Some(MODE_SERVICE_DEVICE), Some(KEYS))).await.unwrap_err();
            assert_eq!(err, want);
            assert!(!err.to_string().contains("s3cr3t") && pill_proto::vault::error_code_ok(err.code()));
        }
        // Not installed: unavailable. Cut output: a provider failure.
        let missing = Arc::new(MockCommandRunner::new());
        assert_eq!(adapter(&missing).pull(&pull_req(None, None)).await.unwrap_err().code(), "provider_unavailable");
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        mock.push(Ok(CliOutput { truncated: true, ..CliOutput::new(0, "[]") }));
        assert_eq!(adapter(&mock).pull(&pull_req(None, Some(KEYS))).await.unwrap_err(), SyncError::Provider("output_too_large".into()));
    }

    #[test]
    fn failures_match_whole_words_only() {
        let said = |text: &str| classify_failure(&failed(text).unwrap());
        for text in ["error: the request was blocked by a proxy", "error: vault unlocked but failed", "error: a design in progress", "error: the vault is unlockedness"] {
            assert_eq!(said(text), SyncError::Provider("dcli_failed".into()), "{text}");
        }
        assert_eq!(said("error: the vault is locked."), SyncError::Locked);
        assert_eq!(said("error: please sign in again"), SyncError::Locked);
        assert_eq!(said("Error: Device Credentials Has A Wrong Format"), SyncError::BadCredential, "case aside");
        assert!(has_phrase("a locked b", "locked") && has_phrase("locked", "locked") && !has_phrase("unlocked", "locked") && !has_phrase("locked_out", "locked"));
    }

    #[test]
    fn a_warning_is_never_taken_for_why_a_run_failed() {
        let said = |stderr: &str, stdout: &str| classify_failure(&CliOutput { status: 1, stdout: Zeroizing::new(stdout.as_bytes().to_vec()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false });
        let network = SyncError::Provider("dcli_network".into());
        // As dcli says it on a Linux hub with no OS keychain.
        let warn = "warn: Unable to reach OS keychain because of error: \"SS error\", so its use has been disabled. Until then, you will have to retype your master password each time.";
        let auth = "error: Error during authentication";
        for (stderr, stdout, want) in [
            (format!("{warn}\n{auth}"), String::new(), SyncError::BadCredential),
            (auth.to_owned(), warn.to_owned(), SyncError::BadCredential),
            (format!("{warn}\nerror: getaddrinfo ENOTFOUND api.dashlane.com"), String::new(), network.clone()),
            (format!("  WARN: {}\nerror: getaddrinfo ENOTFOUND api.dashlane.com", &warn[6..]), String::new(), network),
            (format!("{warn}\nerror: something odd"), String::new(), SyncError::Provider("dcli_failed".into())),
            ("error: Please enter your master password".to_owned(), String::new(), SyncError::Locked),
            (format!("{warn}\nerror: Please enter your master password"), String::new(), SyncError::Locked),
            // Nothing but warnings: they are all there is to read.
            (format!("{warn}\n\n"), String::new(), SyncError::Locked),
        ] {
            assert_eq!(said(&stderr, &stdout), want, "{stderr:?} {stdout:?}");
        }
        // Coloured, as dcli 6.2652.0 prints them to a pipe too.
        let coloured = format!("\u{1b}[33mwarn: \u{1b}[0m{}\n", &warn[6..]);
        assert_eq!(said("\u{1b}[31merror: Error during authentication\u{1b}[0m\n", &coloured), SyncError::BadCredential);
        assert_eq!(said("\u{1b}[31merror: something odd\u{1b}[0m\n", &coloured), SyncError::Provider("dcli_failed".into()), "a coloured warning is a warning");
        assert_eq!(said("\u{1b}[31mlocked\u{1b}[0m", ""), SyncError::Locked, "a colour is no part of a word");
    }

    #[tokio::test]
    async fn a_live_fetch_takes_the_very_id() {
        let req = |id: &str| JitFetchRequest { source_id: "vs_dl".into(), external_id: id.into(), vault: None, secrets: secrets(Some(KEYS)), settings: settings(MODE_SERVICE_DEVICE) };
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        mock.push_ok(vault_json());
        let item = adapter(&mock).jit_fetch(&req("{CCCC-3333}")).await.unwrap();
        assert_eq!((item.label.as_str(), item.password.as_str()), ("Bank", "pw3"));
        assert_eq!(mock.runs()[0].args, ["password", "id={CCCC-3333}", "--output", "json"]);

        // A filter matches within a value: a near id is not the item.
        mock.push_ok(vault_json());
        assert_eq!(adapter(&mock).jit_fetch(&req("{CCCC-333")).await.unwrap_err(), SyncError::NotFound);
        mock.push_ok("[]");
        assert_eq!(adapter(&mock).jit_fetch(&req("{DDDD-4444}")).await.unwrap_err(), SyncError::NotFound);
        mock.push(failed(WRONG_FORMAT));
        assert_eq!(adapter(&mock).jit_fetch(&req("{AAAA-1111}")).await.unwrap_err(), SyncError::BadCredential);
        let runs = mock.runs().len();
        let long = "a".repeat(ID_MOST + 1);
        for bad in ["", "--output=clipboard", "id with space", long.as_str()] {
            assert!(matches!(adapter(&mock).jit_fetch(&req(bad)).await, Err(SyncError::Invalid(_))), "{bad}");
        }
        assert_eq!(mock.runs().len(), runs, "a bad id never reaches the CLI");
        mock.assert_never_in_args(KEYS);
        mock.assert_never_in_args(PASSWORD);
    }

    #[tokio::test]
    async fn a_push_is_refused_as_read_only_and_runs_nothing() {
        let mock = Arc::new(MockCommandRunner::new().installed(DCLI));
        let item = ExternalItem::new("{AAAA-1111}", "GitHub").with(|i| i.password = PASSWORD.into());
        for op in [WritebackOp::Upsert, WritebackOp::Delete] {
            let req = PushRequest { source_id: "vs_dl".into(), op, item: item.clone(), base_revision: Some("h1:x".into()), changed: BTreeSet::from([pill_proto::vault::ItemField::Password]), urls_given: None, secrets: secrets(Some(KEYS)), settings: BTreeMap::new() };
            assert_eq!(adapter(&mock).push(&req).await.unwrap_err(), SyncError::ReadOnly);
        }
        assert!(mock.runs().is_empty());
        // Through the registry, refused before the adapter is asked.
        let mut registry = ProviderRegistry::empty();
        registry.register(Box::new(adapter(&mock)));
        let req = PushRequest { source_id: "vs_dl".into(), op: WritebackOp::Upsert, item, base_revision: None, changed: BTreeSet::new(), urls_given: None, secrets: secrets(None), settings: BTreeMap::new() };
        assert_eq!(registry.push(crate::SyncLocality::Hub, VaultProvider::Dashlane, &req).await.unwrap_err(), SyncError::ReadOnly);
    }

    #[test]
    fn totp_keys_become_otpauth_uris() {
        assert_eq!(totp_uri(None, Some("jbsw-y3dp ehpk3pxp=="), "Acme Corp", "a@b.c").as_deref(), Some("otpauth://totp/Acme%20Corp:a%40b.c?secret=JBSWY3DPEHPK3PXP&issuer=Acme%20Corp"));
        assert_eq!(totp_uri(None, Some("JBSWY3DP"), "", "").as_deref(), Some("otpauth://totp/Dashlane?secret=JBSWY3DP"));
        assert_eq!(totp_uri(None, Some("OTPAUTH://totp/X?secret=AB"), "I", "a").as_deref(), Some("OTPAUTH://totp/X?secret=AB"));
        assert_eq!(totp_uri(Some("not a uri"), Some("JBSWY3DP"), "I", "").as_deref(), Some("otpauth://totp/I?secret=JBSWY3DP&issuer=I"));
        assert_eq!(totp_uri(None, Some("not base32!"), "I", "a"), None);
        assert_eq!(totp_uri(None, Some("  "), "I", "a"), None);
        assert_eq!(totp_uri(None, None, "I", "a"), None);
    }

    #[test]
    fn times_read_as_milliseconds() {
        assert_eq!(millis(Some("1766000000")), Some(1_766_000_000_000));
        assert_eq!(millis(Some("1766000000123")), Some(1_766_000_000_123));
        assert_eq!((millis(Some("0")), millis(Some("soon")), millis(None)), (None, None, None));
    }
}
