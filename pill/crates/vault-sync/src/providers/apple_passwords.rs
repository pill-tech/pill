//! Apple Passwords (macOS), VS-2A: two ways in, both read only.
//!
//! - **Bridge** (`settings.mode = "bridge"`, the default): the `apw` CLI
//!   (bendews/apw), which reaches Apple's iCloud Passwords through its
//!   browser extension, run through a [`CommandRunner`]. What Pill asks of
//!   it, every answer JSON (`{"results": [..], "status": 0}` on success;
//!   `{"error": .., "status": N}` on standard error, exiting `N`, else):
//!   - `apw pw list <domain> -j`: the accounts saved for a domain
//!   - `apw pw get <domain> <username> -j`: one account, its password with it
//!
//!   The extension answers by domain alone, so a pull reads the domains the
//!   source's scope allows (and those of an export file, when one is set);
//!   with none it reads nothing and says so (`complete: false`, so nothing
//!   is taken as deleted).
//!   With `settings.unattended_unlock` on, the bridge is told the opt-in
//!   Keychain service it may unlock with ([`UNLOCK_KEYCHAIN_SERVICE`], in
//!   [`UNLOCK_SERVICE_ENV`]): one general name every owner opts into, never
//!   a person's own.
//! - **Export** (`settings.mode = "export"`): an Apple Passwords
//!   CSV export, or a FIDO Credential Exchange (CXF) JSON export, at
//!   `settings.export_path`, plain or in a `.zip`. Parsed here in pure Rust:
//!   the whole vault, for a first pull.
//!
//! Nothing is written back: a push is refused as [`SyncError::ReadOnly`]
//! before anything runs. `apw pw save` opens macOS's own "Save Password?"
//! dialog, which holds up every other `apw` run until it is answered, and
//! once answered it exits 0 with `{"status":0}` having saved nothing (seen
//! live on macOS 27.0.1). `apw` has no command that deletes.
//!
//! Apple Passwords shows Pill no revision, so an item's revision is its
//! keyed fingerprint ([`item_hash`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use pill_proto::vault::{domain_ok, SecretKind};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use zeroize::{Zeroize, Zeroizing};

use crate::cli::{CliError, CliOutput, CliSpec, CommandRunner, SystemCommandRunner};
use crate::*;

/// The opt-in Keychain service the bridge may unlock with, unattended: one
/// general name the owner creates, never a person's own item.
pub const UNLOCK_KEYCHAIN_SERVICE: &str = "dev.pill.node.macos-unlock";
/// Where the bridge is told that service's name.
pub const UNLOCK_SERVICE_ENV: &str = "PILL_MACOS_UNLOCK_SERVICE";
/// Where the bridge is told its isolated browser profile.
pub const PROFILE_DIR_ENV: &str = "PILL_APW_PROFILE_DIR";
/// The bridge's program, by name or as an absolute path's last part.
pub const DEFAULT_APW: &str = "apw";
/// An export file's most, in bytes (and a zipped entry's, unpacked).
pub const EXPORT_BYTES_MOST: usize = 64 * 1024 * 1024;
/// The most domains one bridge pull reads (the rest left out, `truncated`).
pub const DOMAINS_MOST: usize = 500;
/// The most accounts one domain gives a bridge pull (the rest left out,
/// `truncated`).
pub const ACCOUNTS_MOST: usize = 64;
/// How long one bridge pull may read before it stops and returns what it
/// has (`truncated`): with one run's longest timeout (30 s) after it, well
/// within the hub's wait for a node's pull (180 s).
pub const PULL_BUDGET: Duration = Duration::from_secs(140);
/// What a probe asks the extension for: a domain no one has saved.
const PROBE_DOMAIN: &str = "example.invalid";
/// What an `apw` id begins with: `apw:<domain>:<account tag>`.
const ID_PREFIX: &str = "apw:";

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const GET_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Bridge,
    Export,
}

/// A source's non-secret settings, read.
#[derive(Clone, Debug)]
struct Settings {
    mode: Mode,
    bin: String,
    unattended: bool,
    profile_dir: Option<String>,
    export_path: Option<PathBuf>,
}

/// Whether `path`'s folder may be written by others than its owner.
#[cfg(unix)]
fn folder_open_to_others(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.parent().and_then(|folder| std::fs::metadata(folder).ok()).is_some_and(|meta| meta.permissions().mode() & 0o022 != 0)
}

#[cfg(not(unix))]
fn folder_open_to_others(_path: &Path) -> bool {
    false
}

/// Whether `bin` may be run as the bridge: `apw` by name, or an absolute
/// path to a program named `apw` in a folder only its owner writes (a
/// setting never runs any other program).
fn bin_ok(bin: &str) -> bool {
    if bin == DEFAULT_APW {
        return true;
    }
    let path = Path::new(bin);
    path.is_absolute() && path.file_name().and_then(|name| name.to_str()) == Some(DEFAULT_APW) && !bin.contains("..") && !folder_open_to_others(path)
}

/// Whether `text` may go on the bridge's argument list: never read as an
/// option (`-…`), one line.
fn arg_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= 1024 && !text.starts_with('-') && !text.chars().any(char::is_control)
}

/// A domain as the bridge is asked for it: a host, lower case, no
/// trailing dot; none for anything that is not one.
fn domain_arg(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let host = if raw.contains("://") { host_of(raw)? } else { raw.trim_end_matches('.').to_ascii_lowercase() };
    (domain_ok(&host) && arg_ok(&host)).then_some(host)
}

/// An account's tag in its id: keyed, so an id kept in the clear (and
/// printed) tells nothing of the username without the source's key.
fn account_tag(salt: &[u8], username: &str) -> String {
    let mut message = Zeroizing::new(Vec::with_capacity(64 + username.len()));
    for part in [&b"pill.vault_sync.apple_passwords.account.v1"[..], username.as_bytes()] {
        message.extend_from_slice(&(part.len() as u64).to_be_bytes());
        message.extend_from_slice(part);
    }
    hex(&crate::hash::hmac_sha256(salt, &message)[..12])
}

fn account_id(salt: &[u8], domain: &str, username: &str) -> String {
    format!("{ID_PREFIX}{domain}:{}", account_tag(salt, username))
}

fn expand_home(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(|home| PathBuf::from(home).join(rest)).unwrap_or_else(|| PathBuf::from(path)),
        None => PathBuf::from(path),
    }
}

fn read_settings(map: &BTreeMap<String, String>) -> Result<Settings, SyncError> {
    let get = |key: &str| map.get(key).map(|value| value.trim()).filter(|value| !value.is_empty());
    let mode = match get("mode").map(str::to_ascii_lowercase).as_deref() {
        None | Some("bridge") => Mode::Bridge,
        Some("export") => Mode::Export,
        Some(_) => return Err(SyncError::Invalid("mode".into())),
    };
    let bin = match get("apw_bin") {
        None => DEFAULT_APW.to_owned(),
        Some(bin) if bin_ok(bin) => bin.to_owned(),
        Some(_) => return Err(SyncError::Invalid("apw_bin".into())),
    };
    let unattended = get("unattended_unlock").is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "on" | "true" | "1" | "yes"));
    // Whole: the bridge starts in another folder than this process's.
    let profile_dir = match get("profile_dir") {
        None => None,
        Some(dir) => Some(std::path::absolute(expand_home(dir)).ok().and_then(|dir| dir.into_os_string().into_string().ok()).ok_or_else(|| SyncError::Invalid("profile_dir".into()))?),
    };
    Ok(Settings { mode, bin, unattended, profile_dir, export_path: get("export_path").map(expand_home) })
}

/// Apple Passwords's adapter: the bridge run through its runner, or an
/// export file read.
#[derive(Clone)]
pub struct ApplePasswordsAdapter {
    runner: Arc<dyn CommandRunner>,
    /// A bridge pull's time ([`PULL_BUDGET`]; a test's shorter).
    pull_budget: Duration,
}

impl Default for ApplePasswordsAdapter {
    /// The system's runner, as built by default: every run without the
    /// hub's master key ([`crate::cli::PILL_SECRET_ENV`]).
    fn default() -> ApplePasswordsAdapter {
        ApplePasswordsAdapter { runner: Arc::new(SystemCommandRunner::default()), pull_budget: PULL_BUDGET }
    }
}

impl fmt::Debug for ApplePasswordsAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApplePasswordsAdapter").finish_non_exhaustive()
    }
}

impl ApplePasswordsAdapter {
    /// With `runner` (a test's [`crate::cli::MockCommandRunner`]).
    pub fn with_runner(runner: Arc<dyn CommandRunner>) -> ApplePasswordsAdapter {
        ApplePasswordsAdapter { runner, pull_budget: PULL_BUDGET }
    }

    /// With a bridge pull's time set to `budget` (a test's).
    #[cfg(test)]
    fn with_pull_budget(mut self, budget: Duration) -> ApplePasswordsAdapter {
        self.pull_budget = budget;
        self
    }

    fn spec(&self, settings: &Settings, args: &[&str], timeout: Duration) -> CliSpec {
        let mut spec = CliSpec::new(settings.bin.clone(), args.iter().copied()).timeout(timeout);
        if settings.unattended {
            spec = spec.env(UNLOCK_SERVICE_ENV, Zeroizing::new(UNLOCK_KEYCHAIN_SERVICE.to_owned()));
        }
        if let Some(dir) = &settings.profile_dir {
            spec = spec.env(PROFILE_DIR_ENV, Zeroizing::new(dir.clone()));
        }
        spec
    }

    /// One bridge run that must succeed with `"status": 0`: its JSON, or
    /// its failure as a fixed error, never its text.
    async fn apw(&self, settings: &Settings, args: &[&str], timeout: Duration) -> Result<Wiped, SyncError> {
        let out = self.runner.run(&self.spec(settings, args, timeout)).await.map_err(cli_error)?;
        if !out.success() {
            return Err(classify(&out, settings.unattended));
        }
        if out.truncated {
            return Err(SyncError::Provider("apw_output_too_large".into()));
        }
        let doc = Wiped::parse(&out.stdout)?;
        match doc.0.get("status").and_then(Value::as_i64) {
            Some(0) => Ok(doc),
            Some(status) => Err(status_error(status, doc.0.get("error").and_then(Value::as_str), settings.unattended)),
            None => Err(SyncError::Provider("unreadable_output".into())),
        }
    }

    /// The account `username` at `domain`, as upstream holds it now.
    async fn get(&self, settings: &Settings, domain: &str, username: &str, salt: &[u8]) -> Result<ExternalItem, SyncError> {
        let doc = self.apw(settings, &["pw", "get", domain, username, "-j"], GET_TIMEOUT).await?;
        let results = doc.0.get("results").and_then(Value::as_array).ok_or_else(|| SyncError::Provider("unreadable_output".into()))?;
        results.iter().filter(|entry| raw(entry, &["username"]) == Some(username)).find_map(|entry| entry_item(entry, domain, salt)).ok_or(SyncError::NotFound)
    }

    /// The usernames saved at `domain` (none when it has no account).
    async fn usernames(&self, settings: &Settings, domain: &str) -> Result<Vec<String>, SyncError> {
        let listed = match self.apw(settings, &["pw", "list", domain, "-j"], LIST_TIMEOUT).await {
            Ok(listed) => listed,
            Err(SyncError::NotFound) => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        let mut named = BTreeSet::new();
        Ok(listed.0.get("results").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| raw(entry, &["username"])).filter(|username| arg_ok(username) && named.insert(*username)).map(str::to_owned).collect())
    }

    /// The domains a bridge pull reads: the scope's allowed ones, and an
    /// export file's when one is set. Whether they are the scope's alone.
    async fn bridge_domains(&self, settings: &Settings, req: &PullRequest) -> Result<(Vec<String>, bool), SyncError> {
        let mut domains: BTreeSet<String> = req.scope.allow_domains.iter().filter_map(|domain| domain_arg(domain)).collect();
        let mut scope_only = true;
        if settings.export_path.is_some() {
            scope_only = false;
            for item in self.pull_export(settings, &req.secrets.salt).await? {
                domains.extend(item.urls.iter().filter_map(|url| host_of(url)).filter_map(|host| domain_arg(&host)));
            }
        }
        Ok((domains.into_iter().collect(), scope_only))
    }

    /// The bridge's pull: each domain's accounts, each read whole.
    async fn pull_bridge(&self, settings: &Settings, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let (domains, scope_only) = self.bridge_domains(settings, req).await?;
        if domains.is_empty() {
            return Ok(PullBatch { items: Vec::new(), complete: false, truncated: false, supports_writeback: None, vaults_listed: None });
        }
        let salt = &req.secrets.salt;
        let started = std::time::Instant::now();
        let mut truncated = domains.len() > DOMAINS_MOST;
        // Whether every listed account of every domain was read.
        let mut whole = true;
        // Domains tried, and the last whose listing failed alone.
        let (mut tried, mut failed, mut last_failure) = (0usize, 0usize, None);
        let mut seen = BTreeSet::new();
        let mut items = Vec::new();
        'domains: for domain in domains.iter().take(DOMAINS_MOST) {
            if started.elapsed() >= self.pull_budget {
                truncated = true;
                break;
            }
            tried += 1;
            let usernames = match self.usernames(settings, domain).await {
                Ok(usernames) => usernames,
                Err(err) if skippable(&err) => {
                    whole = false;
                    failed += 1;
                    last_failure = Some(err);
                    continue;
                }
                Err(err) => return Err(err),
            };
            if usernames.len() > ACCOUNTS_MOST {
                truncated = true;
            }
            for username in usernames.iter().take(ACCOUNTS_MOST) {
                if started.elapsed() >= self.pull_budget {
                    truncated = true;
                    break 'domains;
                }
                let item = match self.get(settings, domain, username, salt).await {
                    Ok(item) => item,
                    // Listed, then gone or unreadable: never taken as deleted.
                    Err(err) if skippable(&err) => {
                        whole = false;
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                if keeps(&item) && scope_takes(&req.scope, &item) && seen.insert(item.external_id.clone()) {
                    items.push(item);
                }
            }
        }
        // Every domain's listing failed: that is the pull's answer, not an
        // empty batch that hides it.
        if tried > 0 && failed == tried {
            if let Some(err) = last_failure {
                return Err(err);
            }
        }
        // Every account of the scope's own domains read: one missing was
        // deleted. Domains taken from an export file may be stale: never.
        Ok(PullBatch { items, complete: scope_only && whole && !truncated, truncated, supports_writeback: None, vaults_listed: None })
    }

    async fn pull_export(&self, settings: &Settings, salt: &[u8]) -> Result<Vec<ExternalItem>, SyncError> {
        let path = settings.export_path.as_ref().ok_or_else(|| SyncError::Invalid("export_path".into()))?;
        let file = tokio::fs::File::open(path).await.map_err(|_| SyncError::Unavailable("export_file_missing".into()))?;
        let meta = file.metadata().await.map_err(|_| SyncError::Unavailable("export_file_unreadable".into()))?;
        if !meta.is_file() {
            return Err(SyncError::Unavailable("export_file_missing".into()));
        }
        if meta.len() > EXPORT_BYTES_MOST as u64 {
            return Err(SyncError::Invalid("export_too_large".into()));
        }
        // Read through a bound, whatever the file grew to since.
        let mut bytes = Zeroizing::new(Vec::with_capacity(meta.len() as usize + 1));
        file.take(EXPORT_BYTES_MOST as u64 + 1).read_to_end(&mut bytes).await.map_err(|_| SyncError::Unavailable("export_file_unreadable".into()))?;
        if bytes.len() > EXPORT_BYTES_MOST {
            return Err(SyncError::Invalid("export_too_large".into()));
        }
        parse_export(&bytes, salt)
    }
}

/// A run that did not happen, as a fixed error (never the program's path).
fn cli_error(err: CliError) -> SyncError {
    match err {
        CliError::NotFound(_) => SyncError::Unavailable("apw_not_installed".into()),
        other => SyncError::from(other),
    }
}

/// Whether a bridge run's failure is one domain's or account's alone (it
/// is skipped, the pull never complete), not the bridge's (it stops the
/// pull): locked, refused, not permitted, timed out or not installed.
fn skippable(err: &SyncError) -> bool {
    matches!(err, SyncError::NotFound | SyncError::Provider(_))
}

fn probe_of(state: ProbeState, detail: Option<&str>) -> ProbeResult {
    ProviderProbe { provider: VaultProvider::ApplePasswords, state, detail: detail.map(str::to_owned), supports_writeback: false, node: None }
}

/// Whether an export file is there to read.
fn export_readable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) && std::fs::File::open(path).is_ok()
}

/// `apw --version`'s version (`v1.1.1`), its colours left out; at most 24
/// characters of `[A-Za-z0-9.+-]`.
fn version_of(out: &CliOutput) -> Option<String> {
    let text = out.stdout_str()?;
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    let word = plain.split_whitespace().find(|word| word.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit()))?;
    let version: String = word.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')).take(24).collect();
    (!version.is_empty()).then_some(version)
}

/// An `apw` status other than success, as a fixed error.
fn status_error(status: i64, said: Option<&str>, unattended: bool) -> SyncError {
    match status {
        3 => SyncError::NotFound,
        // Not running or not paired (9); the extension answered wrong (100).
        9 | 100 => SyncError::Locked,
        2 | 6 | 8 => SyncError::Provider("apw_invalid_request".into()),
        4 | 5 => SyncError::Provider("apw_write_failed".into()),
        7 => SyncError::Provider("apw_duplicate".into()),
        _ => classify_text(&said.unwrap_or_default().to_lowercase(), unattended),
    }
}

/// A structured error code (`not_found`), as a fixed error.
fn code_error(code: &str) -> Option<SyncError> {
    Some(match code.trim().to_ascii_lowercase().as_str() {
        "not_found" | "no_results" => SyncError::NotFound,
        "locked" | "invalid_session" | "unauthenticated" | "signed_out" | "not_paired" => SyncError::Locked,
        "needs_permission" | "permission_denied" => SyncError::NeedsPermission,
        "timed_out" | "timeout" => SyncError::TimedOut,
        "bad_credential" => SyncError::BadCredential,
        _ => return None,
    })
}

/// A failed run's fixed error: its JSON's `status` or `error.code` first
/// (standard error, then output), then its standard error's words; never
/// their text.
fn classify(out: &CliOutput, unattended: bool) -> SyncError {
    for bytes in [&out.stderr, &out.stdout] {
        let Ok(doc) = Wiped::parse(bytes) else { continue };
        let error = doc.0.get("error");
        if let Some(found) = error.and_then(|error| error.get("code")).or_else(|| doc.0.get("code")).and_then(Value::as_str).and_then(code_error) {
            return found;
        }
        if let Some(status) = doc.0.get("status").and_then(Value::as_i64).filter(|status| *status != 0) {
            return status_error(status, error.and_then(Value::as_str), unattended);
        }
    }
    classify_text(&Zeroizing::new(String::from_utf8_lossy(&out.stderr).to_lowercase()), unattended)
}

/// Whether a failed run's JSON says no results (`status` 3, or a
/// `not_found` code), as opposed to words that merely read so.
fn structured_not_found(out: &CliOutput) -> bool {
    [&out.stderr, &out.stdout].into_iter().any(|bytes| {
        Wiped::parse(bytes).is_ok_and(|doc| {
            let code = doc.0.get("error").and_then(|error| error.get("code")).or_else(|| doc.0.get("code")).and_then(Value::as_str);
            code.and_then(code_error) == Some(SyncError::NotFound) || (code.is_none() && doc.0.get("status").and_then(Value::as_i64) == Some(3))
        })
    })
}

fn classify_text(said: &str, unattended: bool) -> SyncError {
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    // The Keychain is read only to unlock unattended: its words mean
    // nothing otherwise (an item "not found in iCloud Keychain" is gone).
    if unattended && has(&["keychain"]) {
        if has(&["denied", "not allowed", "interaction", "authorization", "errsecauthfailed"]) {
            return SyncError::NeedsPermission;
        }
        if has(&["could not be found in the keychain", "itemnotfound", "errsecitemnotfound"]) {
            return SyncError::Locked;
        }
    }
    if has(&["timed out", "timeout", "timed_out"]) {
        return SyncError::TimedOut;
    }
    if has(&["not_found", "not found", "no such item", "no results", "unknown id"]) {
        return SyncError::NotFound;
    }
    if has(&["needs_permission", "permission", "not permitted", "denied", "tcc", "accessibility", "automation"]) {
        return SyncError::NeedsPermission;
    }
    if has(&["invalid pin", "wrong pin", "bad pin", "bad_credential", "bad credential", "incorrect password"]) {
        return SyncError::BadCredential;
    }
    if has(&["locked", "unlock", "not running", "not authenticated", "unauthenticated", "not signed in", "signed out", "signed_out", "sign in", "auth required", "authentication required", "session expired", "pin required"]) {
        return SyncError::Locked;
    }
    SyncError::Provider("apw_failed".into())
}

struct Wiped(Value);

impl Wiped {
    fn parse(bytes: &[u8]) -> Result<Wiped, SyncError> {
        serde_json::from_slice(bytes).map(Wiped).map_err(|_| SyncError::Provider("unreadable_output".into()))
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(list) => list.iter_mut().for_each(wipe),
        Value::Object(map) => map.values_mut().for_each(wipe),
        _ => {}
    }
}

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

/// The first of `keys` that is a non-empty string, trimmed.
fn text<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| obj.get(*key).and_then(Value::as_str)).map(str::trim).filter(|text| !text.is_empty())
}

/// A string kept as it is (a password's spaces are its own).
fn raw<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| obj.get(*key).and_then(Value::as_str)).filter(|text| !text.is_empty())
}

fn id_of(obj: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match obj.get(*key)? {
        Value::String(id) if !id.trim().is_empty() => Some(id.trim().to_owned()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    })
}

/// Epoch seconds or milliseconds to milliseconds.
fn epoch_ms(n: i64) -> Option<pill_proto::Millis> {
    match n {
        n if n < 0 => None,
        n if n < 100_000_000_000 => n.checked_mul(1000),
        n => Some(n),
    }
}

fn millis_of(value: &Value) -> Option<pill_proto::Millis> {
    match value {
        Value::Number(n) => epoch_ms(n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))?),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => epoch_ms(s.parse().ok()?),
        Value::String(s) => rfc3339_ms(s.trim()),
        _ => None,
    }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SS[.fff](Z|±HH:MM)` to epoch milliseconds.
fn rfc3339_ms(s: &str) -> Option<pill_proto::Millis> {
    let b = s.as_bytes();
    let num = |from: usize, to: usize| -> Option<i64> { s.get(from..to).filter(|part| part.bytes().all(|c| c.is_ascii_digit()))?.parse().ok() };
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !matches!(b[10], b'T' | b't' | b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d, h, mi, sec) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut at = 19;
    let mut ms = 0i64;
    if b.get(at) == Some(&b'.') {
        let start = at + 1;
        at = start;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        if at == start {
            return None;
        }
        let frac = &s[start..at.min(start + 3)];
        ms = frac.parse::<i64>().ok()? * 10i64.pow(3 - frac.len() as u32);
    }
    let offset = match &s[at..] {
        "" | "Z" | "z" => 0,
        zone if zone.len() == 6 && matches!(zone.as_bytes()[0], b'+' | b'-') && zone.as_bytes()[3] == b':' => {
            let minutes = num(at + 1, at + 3)? * 60 + num(at + 4, at + 6)?;
            if zone.starts_with('-') {
                -minutes
            } else {
                minutes
            }
        }
        _ => return None,
    };
    let secs = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset * 60;
    (secs >= 0).then_some(secs * 1000 + ms)
}

fn percent(text: &str, out: &mut String) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
}

/// An `otpauth://totp/` URI for a base32 key; none if it is no key.
fn otpauth_uri(secret: &str, issuer: &str, account: &str, digits: Option<u64>, period: Option<u64>, algorithm: Option<&str>) -> Option<String> {
    let key: Zeroizing<String> = Zeroizing::new(secret.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect());
    let body = key.trim_end_matches('=');
    if body.len() < 8 || !body.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7')) {
        return None;
    }
    let (issuer, account) = (issuer.trim(), account.trim());
    let mut uri = Zeroizing::new(String::with_capacity(96 + body.len() + 3 * (2 * issuer.len() + account.len())));
    uri.push_str("otpauth://totp/");
    match (issuer.is_empty(), account.is_empty()) {
        (false, false) => {
            percent(issuer, &mut uri);
            uri.push(':');
            percent(account, &mut uri);
        }
        (false, true) => percent(issuer, &mut uri),
        (true, false) => percent(account, &mut uri),
        (true, true) => uri.push_str("Login"),
    }
    uri.push_str("?secret=");
    uri.push_str(body);
    if !issuer.is_empty() {
        uri.push_str("&issuer=");
        percent(issuer, &mut uri);
    }
    match algorithm.map(|a| a.trim().to_ascii_uppercase().replace('-', "")).as_deref() {
        Some("SHA256") => uri.push_str("&algorithm=SHA256"),
        Some("SHA512") => uri.push_str("&algorithm=SHA512"),
        _ => {}
    }
    if let Some(digits @ 7..=8) = digits {
        uri.push_str(&format!("&digits={digits}"));
    }
    if let Some(period) = period.filter(|p| *p != 30 && (1..=600).contains(p)) {
        uri.push_str(&format!("&period={period}"));
    }
    Some(std::mem::take(&mut *uri))
}

/// A TOTP field as kept: an `otpauth://` URI as it is, a bare base32 key
/// made into one; anything else none.
fn normalize_totp(raw: &str, issuer: &str, account: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.get(..10).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://")) {
        return Some(raw.to_owned());
    }
    otpauth_uri(raw, issuer, account, None, None, None)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A stable id for an item the manager gave none: keyed, so it tells
/// nothing of the item without the source's key.
fn synth_id(salt: &[u8], item: &ExternalItem) -> String {
    let mut message = Zeroizing::new(Vec::with_capacity(128));
    for part in [&b"pill.vault_sync.apple_passwords.id.v1"[..], item.label.as_bytes(), item.urls.first().map(String::as_bytes).unwrap_or_default(), item.username.as_bytes()] {
        message.extend_from_slice(&(part.len() as u64).to_be_bytes());
        message.extend_from_slice(part);
    }
    format!("ap_{}", hex(&crate::hash::hmac_sha256(salt, &message)[..16]))
}

/// An item made whole: urls normalized and deduplicated, a label where it
/// had none, its TOTP key a URI, its kind, an id, and its fingerprint.
fn finish(mut item: ExternalItem, salt: &[u8]) -> ExternalItem {
    let mut urls: Vec<String> = Vec::new();
    for url in std::mem::take(&mut item.urls) {
        let url = url.trim();
        if url.is_empty() {
            continue;
        }
        let url = normalize_url(url).unwrap_or_else(|| url.to_owned());
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    item.urls = urls;
    // The strings replaced are wiped, not only let go.
    let trimmed = item.username.trim().to_owned();
    std::mem::replace(&mut item.username, trimmed).zeroize();
    let mut label = item.label.trim().to_owned();
    if label.is_empty() {
        label = item.urls.first().and_then(|url| host_of(url)).or_else(|| (!item.username.is_empty()).then(|| item.username.clone())).unwrap_or_else(|| "Apple Passwords item".to_owned());
    }
    std::mem::replace(&mut item.label, label).zeroize();
    if let Some(mut totp) = item.totp_uri.take() {
        item.totp_uri = normalize_totp(&totp, &item.label, &item.username);
        totp.zeroize();
    }
    if item.notes.as_deref().is_some_and(|notes| notes.trim().is_empty()) {
        item.notes = None;
    }
    item.kind = if !item.password.is_empty() {
        SecretKind::Password
    } else if item.totp_uri.is_some() {
        SecretKind::Totp
    } else {
        SecretKind::Generic
    };
    if item.external_id.trim().is_empty() {
        item.external_id = synth_id(salt, &item);
    }
    item.external_hash = item_hash(salt, &item);
    item
}


fn urls_of(obj: &Value) -> Vec<String> {
    let mut urls = Vec::new();
    for key in ["urls", "uris"] {
        if let Some(list) = obj.get(key).and_then(Value::as_array) {
            urls.extend(list.iter().filter_map(|url| url.as_str().or_else(|| url.get("url").or_else(|| url.get("uri")).and_then(Value::as_str))).map(str::to_owned));
        }
    }
    for key in ["url", "website", "domain", "site"] {
        if let Some(url) = obj.get(key).and_then(Value::as_str) {
            urls.push(url.to_owned());
        }
    }
    urls
}

/// One `apw` account (`username`, `domain`, `sites`, `title`, `password`),
/// normalized: its id `apw:<domain>:<account tag>`, by its own domain
/// where it names one, else the domain it was asked for.
fn entry_item(entry: &Value, asked: &str, salt: &[u8]) -> Option<ExternalItem> {
    let username = raw(entry, &["username"]).filter(|username| arg_ok(username))?;
    let domain = text(entry, &["domain"]).and_then(domain_arg).unwrap_or_else(|| asked.to_owned());
    let mut urls: Vec<String> = entry.get("sites").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    if urls.is_empty() {
        urls.push(domain.clone());
    }
    let item = ExternalItem::new(account_id(salt, &domain, username), text(entry, &["title"]).unwrap_or(&domain)).with(|item| {
        item.username = username.to_owned();
        item.password = raw(entry, &["password"]).unwrap_or_default().to_owned();
        item.urls = urls;
    });
    Some(finish(item, salt))
}

/// Ids made unique within a batch (`-2`, `-3`, … on a repeat).
fn dedupe_ids(items: &mut [ExternalItem]) {
    let mut seen = BTreeSet::new();
    for item in items.iter_mut() {
        if seen.insert(item.external_id.clone()) {
            continue;
        }
        let mut n = 2;
        while !seen.insert(format!("{}-{n}", item.external_id)) {
            n += 1;
        }
        item.external_id = format!("{}-{n}", item.external_id);
    }
}

/// Whether an item holds what the vault keeps: a password or a TOTP key.
fn keeps(item: &ExternalItem) -> bool {
    !item.password.is_empty() || item.totp_uri.is_some()
}


// ---- Export files: CSV, CXF JSON, either in a zip ----

/// An export file's logins: a zip's first CXF/JSON (else CSV) entry, a CXF
/// JSON document, or an Apple Passwords CSV.
fn parse_export(bytes: &[u8], salt: &[u8]) -> Result<Vec<ExternalItem>, SyncError> {
    if bytes.starts_with(b"PK\x03\x04") {
        let inner = unzip_export(bytes)?;
        return parse_export_plain(&inner, salt);
    }
    parse_export_plain(bytes, salt)
}

fn parse_export_plain(bytes: &[u8], salt: &[u8]) -> Result<Vec<ExternalItem>, SyncError> {
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut items = match body.iter().find(|b| !b.is_ascii_whitespace()) {
        None => return Err(SyncError::Provider("export_empty".into())),
        Some(b'{') => parse_cxf(body, salt)?,
        Some(_) => parse_csv_export(body, salt)?,
    };
    items.retain(keeps);
    // Nothing usable (a header alone, no accounts, passkeys only) is never
    // taken for an empty vault: every synced login would be tombstoned.
    if items.is_empty() {
        return Err(SyncError::Provider("export_empty".into()));
    }
    dedupe_ids(&mut items);
    Ok(items)
}

/// A CXF field: a string, or `{"fieldType": .., "value": ..}`.
fn cxf_field<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    let field = obj.get(key)?;
    field.as_str().or_else(|| field.get("value").and_then(Value::as_str)).filter(|text| !text.is_empty())
}

/// One CXF item with credentials, normalized; none without any.
fn cxf_item(obj: &Value, vault: Option<&str>, salt: &[u8]) -> Option<ExternalItem> {
    let credentials = obj.get("credentials").and_then(Value::as_array)?;
    let title = text(obj, &["title", "name"]).unwrap_or_default();
    let mut item = ExternalItem::new(id_of(obj, &["id"]).unwrap_or_default(), title);
    let mut urls: Vec<String> = obj.get("scope").and_then(|scope| scope.get("urls")).and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    urls.extend(urls_of(obj));
    item.urls = urls;
    let mut totp: Option<&Value> = None;
    for credential in credentials {
        match credential.get("type").and_then(Value::as_str).map(|kind| kind.to_ascii_lowercase().replace('_', "-")).as_deref() {
            Some("basic-auth" | "basicauth") => {
                if item.username.is_empty() {
                    item.username = cxf_field(credential, "username").unwrap_or_default().trim().to_owned();
                }
                if item.password.is_empty() {
                    item.password = cxf_field(credential, "password").unwrap_or_default().to_owned();
                }
                item.urls.extend(urls_of(credential));
            }
            Some("totp") if totp.is_none() => totp = Some(credential),
            Some("note") if item.notes.is_none() => item.notes = cxf_field(credential, "content").map(str::to_owned),
            _ => {}
        }
    }
    if let Some(credential) = totp {
        let issuer = cxf_field(credential, "issuer").unwrap_or(title);
        let account = cxf_field(credential, "username").map(str::to_owned).unwrap_or_else(|| item.username.clone());
        item.totp_uri = cxf_field(credential, "secret").and_then(|secret| {
            otpauth_uri(secret, issuer, &account, credential.get("digits").and_then(Value::as_u64), credential.get("period").and_then(Value::as_u64), cxf_field(credential, "algorithm"))
        });
    }
    item.vault = vault.map(str::to_owned);
    item.external_updated_at = ["modifiedAt", "modified_at", "creationAt", "created_at"].iter().find_map(|key| obj.get(*key).and_then(millis_of));
    Some(finish(item, salt))
}

/// A collection's items: full items (an early draft's) read here, and
/// references (`{"item": id}`) noted for the account's own items' vault.
fn walk_collection(collection: &Value, salt: &[u8], depth: usize, out: &mut Vec<ExternalItem>, vault_of: &mut BTreeMap<String, String>) {
    if depth > 8 {
        return;
    }
    let title = text(collection, &["title", "name"]);
    for entry in collection.get("items").and_then(Value::as_array).into_iter().flatten() {
        if entry.get("credentials").is_some() {
            out.extend(cxf_item(entry, title, salt));
        } else if let (Some(id), Some(title)) = (entry.as_str().map(str::to_owned).or_else(|| id_of(entry, &["item", "id"])), title) {
            vault_of.entry(id).or_insert_with(|| title.to_owned());
        }
    }
    for key in ["subCollections", "collections"] {
        for sub in collection.get(key).and_then(Value::as_array).into_iter().flatten() {
            walk_collection(sub, salt, depth + 1, out, vault_of);
        }
    }
}

/// A FIDO CXF export: `accounts[]` (at the top or under `header`), each
/// with its `items[]` and `collections[]`.
fn parse_cxf(bytes: &[u8], salt: &[u8]) -> Result<Vec<ExternalItem>, SyncError> {
    let doc = Wiped::parse(bytes).map_err(|_| SyncError::Provider("export_unreadable".into()))?;
    let root = doc.0.get("header").filter(|header| header.get("accounts").is_some()).unwrap_or(&doc.0);
    let accounts = root.get("accounts").and_then(Value::as_array).ok_or_else(|| SyncError::Provider("export_unrecognized".into()))?;
    let mut out = Vec::new();
    for account in accounts {
        let mut vault_of = BTreeMap::new();
        let mut from_collections = Vec::new();
        for collection in account.get("collections").and_then(Value::as_array).into_iter().flatten() {
            walk_collection(collection, salt, 0, &mut from_collections, &mut vault_of);
        }
        for obj in account.get("items").and_then(Value::as_array).into_iter().flatten() {
            let vault = id_of(obj, &["id"]).and_then(|id| vault_of.get(&id).cloned());
            out.extend(cxf_item(obj, vault.as_deref(), salt));
        }
        let have: BTreeSet<String> = out.iter().map(|item| item.external_id.clone()).collect();
        out.extend(from_collections.into_iter().filter(|item| !have.contains(&item.external_id)));
    }
    Ok(out)
}

/// RFC 4180 rows: quoted fields with `""` escapes, CRLF or LF. Each field
/// is built in a buffer sized up front, wiped when it goes.
fn csv_rows(text: &str) -> Result<Vec<Vec<Zeroizing<String>>>, SyncError> {
    let bad = || SyncError::Provider("export_unreadable".into());
    let b = text.as_bytes();
    let mut rows = Vec::new();
    let mut row: Vec<Zeroizing<String>> = Vec::new();
    let mut i = 0;
    loop {
        let field = if b.get(i) == Some(&b'"') {
            let start = i + 1;
            let mut j = start;
            loop {
                match b.get(j) {
                    None => return Err(bad()),
                    Some(b'"') if b.get(j + 1) == Some(&b'"') => j += 2,
                    Some(b'"') => break,
                    Some(_) => j += 1,
                }
            }
            let quoted = &text[start..j];
            let mut field = Zeroizing::new(String::with_capacity(quoted.len()));
            let mut rest = quoted;
            while let Some(at) = rest.find("\"\"") {
                field.push_str(&rest[..=at]);
                rest = &rest[at + 2..];
            }
            field.push_str(rest);
            i = j + 1;
            field
        } else {
            let start = i;
            while i < b.len() && !matches!(b[i], b',' | b'\n' | b'\r') {
                i += 1;
            }
            Zeroizing::new(text[start..i].to_owned())
        };
        row.push(field);
        match b.get(i) {
            None => {
                rows.push(row);
                break;
            }
            Some(b',') => i += 1,
            Some(b'\r' | b'\n') => {
                i += if b[i] == b'\r' && b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                rows.push(std::mem::take(&mut row));
                if i >= b.len() {
                    break;
                }
            }
            Some(_) => return Err(bad()),
        }
    }
    rows.retain(|row| !(row.len() == 1 && row[0].is_empty()));
    Ok(rows)
}

/// An Apple Passwords CSV (`Title,URL,Username,Password,Notes,OTPAuth`),
/// its columns told by its header.
fn parse_csv_export(bytes: &[u8], salt: &[u8]) -> Result<Vec<ExternalItem>, SyncError> {
    let text = std::str::from_utf8(bytes).map_err(|_| SyncError::Provider("export_unreadable".into()))?;
    let mut rows = csv_rows(text)?.into_iter();
    let header: Vec<String> = rows.next().ok_or_else(|| SyncError::Provider("export_empty".into()))?.iter().map(|name| name.trim().to_ascii_lowercase()).collect();
    let column = |names: &[&str]| header.iter().position(|name| names.contains(&name.as_str()));
    let (title, url, username, password, notes, otp) = (
        column(&["title", "name"]),
        column(&["url", "website", "login_uri"]),
        column(&["username", "login", "login_username"]),
        column(&["password", "login_password"]),
        column(&["notes", "note", "comments"]),
        column(&["otpauth", "otp", "totp", "login_totp"]),
    );
    if password.is_none() && otp.is_none() {
        return Err(SyncError::Provider("export_unrecognized".into()));
    }
    let mut items = Vec::new();
    for row in rows {
        let cell = |at: Option<usize>| at.and_then(|at| row.get(at)).map(|cell| cell.as_str()).unwrap_or_default();
        let item = ExternalItem::new("", cell(title)).with(|item| {
            item.username = cell(username).to_owned();
            item.password = cell(password).to_owned();
            item.urls = vec![cell(url).to_owned()];
            item.totp_uri = Some(cell(otp).to_owned()).filter(|totp| !totp.trim().is_empty());
            item.notes = Some(cell(notes).to_owned()).filter(|notes| !notes.is_empty());
        });
        items.push(finish(item, salt));
    }
    Ok(items)
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A zip's export entry (the first `.cxf`/`.json`, else `.csv`), unpacked:
/// stored or deflated, never encrypted or past [`EXPORT_BYTES_MOST`].
fn unzip_export(zip: &[u8]) -> Result<Zeroizing<Vec<u8>>, SyncError> {
    let bad = || SyncError::Provider("export_unreadable".into());
    let last = zip.len().checked_sub(22).ok_or_else(bad)?;
    let eocd = (last.saturating_sub(65_535)..=last).rev().find(|&at| zip[at..at + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or_else(bad)?;
    let entries = u16_at(zip, eocd + 10).ok_or_else(bad)?;
    let mut at = u32_at(zip, eocd + 16).ok_or_else(bad)? as usize;
    let mut best: Option<(u8, ZipEntry)> = None;
    for _ in 0..entries {
        if u32_at(zip, at) != Some(0x0201_4b50) {
            return Err(bad());
        }
        let field = |off: usize| u16_at(zip, at + off).ok_or_else(bad);
        let (flags, method, name_len, extra_len, comment_len) = (field(8)?, field(10)?, field(28)?, field(30)?, field(32)?);
        let (crc, packed, unpacked, local) = (u32_at(zip, at + 16).ok_or_else(bad)?, u32_at(zip, at + 20).ok_or_else(bad)?, u32_at(zip, at + 24).ok_or_else(bad)?, u32_at(zip, at + 42).ok_or_else(bad)? as usize);
        let name = String::from_utf8_lossy(zip.get(at + 46..at + 46 + name_len).ok_or_else(bad)?).to_ascii_lowercase();
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') || name.starts_with("__macosx/") || name.rsplit('/').next().is_some_and(|leaf| leaf.starts_with("._")) {
            continue;
        }
        let rank = if name.ends_with(".cxf") || name.ends_with(".json") {
            0
        } else if name.ends_with(".csv") {
            1
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|(have, ..)| rank < *have) {
            best = Some((rank, ZipEntry { method, flags, crc, packed, unpacked, local }));
        }
    }
    let (_, ZipEntry { method, flags, crc, packed, unpacked, local }) = best.ok_or_else(|| SyncError::Provider("export_unrecognized".into()))?;
    if flags & 1 != 0 {
        return Err(SyncError::Provider("export_encrypted".into()));
    }
    if packed == u32::MAX || unpacked == u32::MAX {
        return Err(SyncError::Provider("export_unsupported".into()));
    }
    let (packed, unpacked) = (packed as usize, unpacked as usize);
    if unpacked > EXPORT_BYTES_MOST {
        return Err(SyncError::Invalid("export_too_large".into()));
    }
    if u32_at(zip, local) != Some(0x0403_4b50) {
        return Err(bad());
    }
    let start = local + 30 + u16_at(zip, local + 26).ok_or_else(bad)? + u16_at(zip, local + 28).ok_or_else(bad)?;
    let data = zip.get(start..start + packed).ok_or_else(bad)?;
    let body = match method {
        0 if data.len() == unpacked => Zeroizing::new(data.to_vec()),
        8 => inflate(data, unpacked).ok_or_else(bad)?,
        0 => return Err(bad()),
        _ => return Err(SyncError::Provider("export_unsupported".into())),
    };
    // A flipped bit is never taken for a password.
    if crc32(&body) != crc {
        return Err(SyncError::Provider("export_corrupt".into()));
    }
    Ok(body)
}

/// A zip entry as its central directory names it.
struct ZipEntry {
    method: usize,
    flags: usize,
    crc: u32,
    packed: u32,
    unpacked: u32,
    local: usize,
}

/// CRC-32 (IEEE 802.3, as zip keeps it).
fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    !data.iter().fold(!0u32, |crc, &byte| table[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8))
}

/// A canonical Huffman code: how many codes of each length, and the
/// symbols in order.
struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huffman {
    /// None when the lengths over-subscribe the code.
    fn new(lengths: &[u8]) -> Option<Huffman> {
        let mut count = [0u16; 16];
        for &len in lengths {
            count[len as usize & 15] += 1;
        }
        let mut left = 1i32;
        for &n in &count[1..] {
            left = (left << 1) - n as i32;
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0u16; 16];
        let mut next = 0u16;
        for (off, &n) in offs.iter_mut().zip(&count).skip(1) {
            *off = next;
            next += n;
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &len) in lengths.iter().enumerate() {
            if len != 0 {
                symbol[offs[len as usize] as usize] = sym as u16;
                offs[len as usize] += 1;
            }
        }
        Some(Huffman { count, symbol })
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// RFC 1951 inflate into a buffer of exactly `most` bytes' room (so it is
/// never grown and copied), refusing anything past it.
struct Inflater<'a> {
    input: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u32,
    out: Zeroizing<Vec<u8>>,
    most: usize,
}

impl Inflater<'_> {
    fn bits(&mut self, need: u32) -> Option<u32> {
        let mut value = self.bit_buf;
        while self.bit_count < need {
            value |= (*self.input.get(self.pos)? as u32) << self.bit_count;
            self.pos += 1;
            self.bit_count += 8;
        }
        self.bit_buf = if need >= 32 { 0 } else { value >> need };
        self.bit_count -= need;
        Some(value & ((1u32 << need) - 1))
    }

    fn put(&mut self, byte: u8) -> Option<()> {
        if self.out.len() >= self.most {
            return None;
        }
        self.out.push(byte);
        Some(())
    }

    fn decode(&mut self, code: &Huffman) -> Option<u16> {
        let (mut value, mut first, mut index) = (0i32, 0i32, 0i32);
        for &count in &code.count[1..] {
            value |= self.bits(1)? as i32;
            let count = count as i32;
            if value - count < first {
                return code.symbol.get((index + value - first) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            value <<= 1;
        }
        None
    }

    fn stored(&mut self) -> Option<()> {
        self.bit_buf = 0;
        self.bit_count = 0;
        let head = self.input.get(self.pos..self.pos + 4)?;
        let (len, nlen) = (u16::from_le_bytes([head[0], head[1]]), u16::from_le_bytes([head[2], head[3]]));
        if len != !nlen {
            return None;
        }
        self.pos += 4;
        let data = self.input.get(self.pos..self.pos + len as usize)?;
        self.pos += len as usize;
        for &byte in data {
            self.put(byte)?;
        }
        Some(())
    }

    fn codes(&mut self, lens: &Huffman, dists: &Huffman) -> Option<()> {
        loop {
            let sym = self.decode(lens)? as usize;
            match sym {
                0..=255 => self.put(sym as u8)?,
                256 => return Some(()),
                _ => {
                    let sym = sym - 257;
                    let len = *LEN_BASE.get(sym)? as usize + self.bits(LEN_EXTRA[sym] as u32)? as usize;
                    let dsym = self.decode(dists)? as usize;
                    let dist = *DIST_BASE.get(dsym)? as usize + self.bits(DIST_EXTRA[dsym] as u32)? as usize;
                    if dist > self.out.len() {
                        return None;
                    }
                    for _ in 0..len {
                        let byte = self.out[self.out.len() - dist];
                        self.put(byte)?;
                    }
                }
            }
        }
    }

    fn fixed(&mut self) -> Option<()> {
        let mut lengths = [0u8; 288];
        lengths[..144].fill(8);
        lengths[144..256].fill(9);
        lengths[256..280].fill(7);
        lengths[280..].fill(8);
        let lens = Huffman::new(&lengths)?;
        let dists = Huffman::new(&[5u8; 30])?;
        self.codes(&lens, &dists)
    }

    fn dynamic(&mut self) -> Option<()> {
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let nlen = self.bits(5)? as usize + 257;
        let ndist = self.bits(5)? as usize + 1;
        let ncode = self.bits(4)? as usize + 4;
        if nlen > 286 || ndist > 30 {
            return None;
        }
        let mut lengths = [0u8; 320];
        for &at in &ORDER[..ncode] {
            lengths[at] = self.bits(3)? as u8;
        }
        let code = Huffman::new(&lengths[..19])?;
        lengths[..19].fill(0);
        let mut at = 0;
        while at < nlen + ndist {
            let sym = self.decode(&code)?;
            let (value, repeat) = match sym {
                0..=15 => (sym as u8, 1),
                16 => (*lengths.get(at.checked_sub(1)?)?, 3 + self.bits(2)? as usize),
                17 => (0, 3 + self.bits(3)? as usize),
                18 => (0, 11 + self.bits(7)? as usize),
                _ => return None,
            };
            if at + repeat > nlen + ndist {
                return None;
            }
            lengths[at..at + repeat].fill(value);
            at += repeat;
        }
        if lengths[256] == 0 {
            return None;
        }
        let lens = Huffman::new(&lengths[..nlen])?;
        let dists = Huffman::new(&lengths[nlen..nlen + ndist])?;
        self.codes(&lens, &dists)
    }
}

/// A raw deflate stream that unpacks to exactly `size` bytes.
fn inflate(input: &[u8], size: usize) -> Option<Zeroizing<Vec<u8>>> {
    let mut inflater = Inflater { input, pos: 0, bit_buf: 0, bit_count: 0, out: Zeroizing::new(Vec::with_capacity(size)), most: size };
    loop {
        let last = inflater.bits(1)?;
        match inflater.bits(2)? {
            0 => inflater.stored()?,
            1 => inflater.fixed()?,
            2 => inflater.dynamic()?,
            _ => return None,
        }
        if last == 1 {
            break;
        }
    }
    (inflater.out.len() == size).then_some(inflater.out)
}


#[async_trait]
impl VaultSyncAdapter for ApplePasswordsAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::ApplePasswords
    }

    /// Never written back to, by the bridge or an export (the module docs
    /// say why).
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: false, supports_jit: false, supports_hub_cloud: false, supports_machine_local: true, default_locality: SyncLocality::MachinePool }
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        if ctx.on_hub || ctx.in_sandbox || ctx.os != "macos" {
            return probe_of(ProbeState::Unavailable, None);
        }
        let Ok(settings) = read_settings(&ctx.settings) else {
            return probe_of(ProbeState::Missing, Some("invalid_settings"));
        };
        if settings.mode == Mode::Export {
            return match &settings.export_path {
                None => probe_of(ProbeState::Missing, Some("export_path_not_set")),
                Some(path) if export_readable(path) => probe_of(ProbeState::Ready, Some("export · read only")),
                Some(_) => probe_of(ProbeState::Missing, Some("export_file_missing")),
            };
        }
        if self.runner.which(&settings.bin).is_none() {
            return probe_of(ProbeState::Missing, Some("apw_not_installed"));
        }
        let out = match self.runner.run(&self.spec(&settings, &["pw", "list", PROBE_DOMAIN, "-j"], PROBE_TIMEOUT)).await {
            Ok(out) => out,
            Err(CliError::NotFound(_)) => return probe_of(ProbeState::Missing, Some("apw_not_installed")),
            Err(CliError::TimedOut) => return probe_of(ProbeState::Locked, Some("apw_timed_out")),
            Err(CliError::Spawn(_)) => return probe_of(ProbeState::Missing, Some("apw_spawn_failed")),
            Err(CliError::Io(_)) => return probe_of(ProbeState::Missing, Some("apw_io_failed")),
        };
        let state = if out.success() {
            // Ready only on the answer `apw` gives: never on any exit 0.
            let answered = Wiped::parse(&out.stdout).is_ok_and(|doc| doc.0.get("status").and_then(Value::as_i64) == Some(0) && doc.0.get("results").is_some_and(Value::is_array));
            if !answered {
                return probe_of(ProbeState::Missing, Some("apw_unexpected_output"));
            }
            ProbeState::Ready
        } else {
            match classify(&out, settings.unattended) {
                // No account at the probe's domain, as apw's own JSON says:
                // the extension answered. Words alone prove nothing.
                SyncError::NotFound if structured_not_found(&out) => ProbeState::Ready,
                SyncError::NeedsPermission => ProbeState::NeedsPermission,
                SyncError::Unavailable(_) => ProbeState::Missing,
                _ => ProbeState::Locked,
            }
        };
        let version = match state {
            ProbeState::Ready => self.runner.run(&self.spec(&settings, &["--version"], VERSION_TIMEOUT)).await.ok().filter(CliOutput::success).and_then(|out| version_of(&out)),
            _ => None,
        };
        let said = match state {
            ProbeState::Ready => "ready",
            ProbeState::NeedsPermission => "needs permission",
            ProbeState::Missing => "unavailable",
            _ => "locked",
        };
        let mut detail = match version {
            Some(version) => format!("apw {version} · {said}"),
            None => format!("apw · {said}"),
        };
        if settings.unattended {
            detail.push_str(" · unattended unlock");
        }
        probe_of(state, Some(&detail))
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let settings = read_settings(&req.settings)?;
        match settings.mode {
            Mode::Bridge => self.pull_bridge(&settings, req).await,
            Mode::Export => {
                let items = self.pull_export(&settings, &req.secrets.salt).await?;
                let items = items.into_iter().filter(|item| scope_takes(&req.scope, item)).collect();
                Ok(PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None })
            }
        }
    }

    async fn push(&self, _req: &PushRequest) -> Result<PushOutcome, SyncError> {
        Err(SyncError::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::MockCommandRunner;
    use pill_proto::vault::ItemField;

    const SALT: &[u8] = b"test-salt";

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn mac(pairs: &[(&str, &str)]) -> ProbeContext {
        ProbeContext { on_hub: false, in_sandbox: false, os: "macos".into(), settings: map(pairs) }
    }

    fn with(mock: &Arc<MockCommandRunner>) -> ApplePasswordsAdapter {
        ApplePasswordsAdapter::with_runner(mock.clone())
    }

    fn installed() -> Arc<MockCommandRunner> {
        Arc::new(MockCommandRunner::new().installed("apw"))
    }

    fn failed(status: i32, stderr: &str) -> Result<CliOutput, CliError> {
        Ok(CliOutput { status, stdout: Zeroizing::new(Vec::new()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false })
    }

    fn secrets() -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: None }
    }

    fn pull_req(pairs: &[(&str, &str)]) -> PullRequest {
        PullRequest { source_id: "vs_ap".into(), secrets: secrets(), settings: map(pairs), ..Default::default() }
    }

    fn push_req(op: WritebackOp, item: ExternalItem, base: Option<String>, changed: &[ItemField], pairs: &[(&str, &str)]) -> PushRequest {
        PushRequest { source_id: "vs_ap".into(), op, item, base_revision: base, changed: changed.iter().copied().collect(), secrets: secrets(), settings: map(pairs) }
    }


    fn temp_file(name: &str, bytes: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-ap-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
    }

    /// A one-entry zip, its CRC-32 `crc`.
    fn zip_of(name: &str, method: u16, data: &[u8], unpacked: usize, crc: u32) -> Vec<u8> {
        let mut zip = Vec::new();
        let le16 = |v: u16| v.to_le_bytes();
        let le32 = |v: u32| v.to_le_bytes();
        zip.extend_from_slice(&le32(0x0403_4b50));
        zip.extend_from_slice(&le16(20));
        zip.extend_from_slice(&le16(0));
        zip.extend_from_slice(&le16(method));
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&le32(crc));
        zip.extend_from_slice(&le32(data.len() as u32));
        zip.extend_from_slice(&le32(unpacked as u32));
        zip.extend_from_slice(&le16(name.len() as u16));
        zip.extend_from_slice(&le16(0));
        zip.extend_from_slice(name.as_bytes());
        zip.extend_from_slice(data);
        let cd = zip.len();
        zip.extend_from_slice(&le32(0x0201_4b50));
        zip.extend_from_slice(&le16(20));
        zip.extend_from_slice(&le16(20));
        zip.extend_from_slice(&le16(0));
        zip.extend_from_slice(&le16(method));
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&le32(crc));
        zip.extend_from_slice(&le32(data.len() as u32));
        zip.extend_from_slice(&le32(unpacked as u32));
        zip.extend_from_slice(&le16(name.len() as u16));
        zip.extend_from_slice(&[0; 12]);
        zip.extend_from_slice(&le32(0));
        zip.extend_from_slice(name.as_bytes());
        let cd_len = zip.len() - cd;
        zip.extend_from_slice(&le32(0x0605_4b50));
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&le16(1));
        zip.extend_from_slice(&le16(1));
        zip.extend_from_slice(&le32(cd_len as u32));
        zip.extend_from_slice(&le32(cd as u32));
        zip.extend_from_slice(&le16(0));
        zip
    }


    const LIST_GH: &str = r#"{"results":[{"username":"alice@example.com","domain":"github.com","sites":["github.com"]},{"username":"bot","domain":"github.com"},{"username":"-rf","domain":"github.com"}],"status":0}"#;
    const GET_ALICE: &str = r#"{"results":[{"username":"alice@example.com","domain":"github.com","title":"GitHub","password":"gh-pa55-SECRET","sites":["github.com","gist.github.com"]}],"status":0}"#;
    const GET_BOT: &str = r#"{"results":[{"username":"bot","domain":"github.com","password":"bot-SECRET"}],"status":0}"#;
    const NO_RESULTS: &str = r#"{"error":"No results found","status":3,"results":[]}"#;
    const NOT_RUNNING: &str = r#"{"error":"APW is not running or not authenticated, run `apw start` then `apw auth`","status":9,"results":[]}"#;

    fn alice() -> ExternalItem {
        let doc: Value = serde_json::from_str(GET_ALICE).unwrap();
        entry_item(&doc["results"][0], "github.com", SALT).unwrap()
    }

    fn alice_id() -> String {
        format!("apw:github.com:{}", account_tag(SALT, "alice@example.com"))
    }

    /// `apw` failing as it does: its JSON on standard error, exiting its status.
    fn apw_error(json: &str) -> Result<CliOutput, CliError> {
        let status = serde_json::from_str::<Value>(json).unwrap()["status"].as_i64().unwrap() as i32;
        failed(status, json)
    }

    fn scoped(domains: &[&str]) -> PullRequest {
        PullRequest { scope: VaultSourceScope { allow_domains: domains.iter().map(|d| (*d).to_owned()).collect(), ..Default::default() }, ..pull_req(&[]) }
    }

    #[tokio::test]
    async fn probe_matrix() {
        let mock = installed();
        let adapter = with(&mock);
        for ctx in [ProbeContext { on_hub: true, ..mac(&[]) }, ProbeContext { in_sandbox: true, ..mac(&[]) }, ProbeContext { os: "linux".into(), ..mac(&[]) }] {
            let probe = adapter.probe(&ctx).await;
            assert_eq!((probe.state, probe.supports_writeback), (ProbeState::Unavailable, false));
        }
        assert!(mock.runs().is_empty(), "nothing is run where it cannot be");

        let missing = Arc::new(MockCommandRunner::new());
        let probe = with(&missing).probe(&mac(&[])).await;
        assert_eq!((probe.state, probe.detail.as_deref(), probe.supports_writeback), (ProbeState::Missing, Some("apw_not_installed"), false));
        assert!(missing.runs().is_empty());

        mock.push_ok(br#"{"results":[],"status":0}"#.to_vec());
        mock.push_ok(b"\x1b[1mapw\x1b[22m \x1b[94mv1.1.1-beta.1\x1b[39m\n".to_vec());
        let probe = adapter.probe(&mac(&[])).await;
        assert_eq!((probe.state, probe.detail.as_deref(), probe.supports_writeback), (ProbeState::Ready, Some("apw v1.1.1-beta.1 · ready"), false));
        let runs = mock.runs();
        assert_eq!((runs[0].args.clone(), runs[1].args.clone()), (vec!["pw".to_owned(), "list".into(), "example.invalid".into(), "-j".into()], vec!["--version".to_owned()]));
        assert!(runs.iter().all(|run| run.program == "apw" && run.env_keys.is_empty() && run.stdin_bytes.is_none()));

        let cases: Vec<(Result<CliOutput, CliError>, ProbeState, Option<&str>)> = vec![
            (Ok(CliOutput::new(0, b"OK".to_vec())), ProbeState::Missing, Some("apw_unexpected_output")),
            (Ok(CliOutput::new(0, br#"{"status":0}"#.to_vec())), ProbeState::Missing, Some("apw_unexpected_output")),
            (apw_error(NOT_RUNNING), ProbeState::Locked, Some("apw · locked")),
            (apw_error(NO_RESULTS), ProbeState::Ready, Some("apw · ready")),
            // Words that read "not found" are no answer from the extension.
            (failed(1, "No results found"), ProbeState::Locked, Some("apw · locked")),
            (failed(1, "Operation not permitted (TCC)"), ProbeState::NeedsPermission, Some("apw · needs permission")),
            (Err(CliError::TimedOut), ProbeState::Locked, Some("apw_timed_out")),
            (Err(CliError::Spawn("PermissionDenied".into())), ProbeState::Missing, Some("apw_spawn_failed")),
            (Err(CliError::Io("BrokenPipe".into())), ProbeState::Missing, Some("apw_io_failed")),
        ];
        for (answer, state, detail) in cases {
            let mock = installed();
            mock.push(answer);
            let probe = with(&mock).probe(&mac(&[])).await;
            assert_eq!((probe.state, probe.detail.as_deref(), probe.supports_writeback), (state, detail, false));
        }

        let mock = installed();
        mock.push_ok(br#"{"results":[],"status":0}"#.to_vec());
        let probe = with(&mock).probe(&mac(&[("unattended_unlock", "on")])).await;
        assert_eq!((probe.state, probe.detail.as_deref()), (ProbeState::Ready, Some("apw · ready · unattended unlock")));
        assert_eq!(mock.runs()[0].env_keys, vec![UNLOCK_SERVICE_ENV.to_owned()]);

        let path = temp_file("probe.csv", b"Title,URL,Username,Password,Notes,OTPAuth\n");
        let mock = installed();
        let adapter = with(&mock);
        let probe = adapter.probe(&mac(&[("mode", "export"), ("export_path", path.to_str().unwrap())])).await;
        assert_eq!((probe.state, probe.supports_writeback), (ProbeState::Ready, false));
        let probe = adapter.probe(&mac(&[("mode", "export"), ("export_path", "/no/such/export.csv")])).await;
        assert_eq!((probe.state, probe.detail.as_deref(), probe.supports_writeback), (ProbeState::Missing, Some("export_file_missing"), false));
        let probe = adapter.probe(&mac(&[("mode", "export")])).await;
        assert_eq!((probe.state, probe.detail.as_deref()), (ProbeState::Missing, Some("export_path_not_set")));
        assert!(mock.runs().is_empty(), "export mode runs nothing");
    }

    #[tokio::test]
    async fn bridge_pull_reads_each_scoped_domains_accounts() {
        let mock = installed();
        mock.push(apw_error(NO_RESULTS));
        mock.push_ok(LIST_GH.as_bytes().to_vec());
        mock.push_ok(GET_ALICE.as_bytes().to_vec());
        mock.push_ok(GET_BOT.as_bytes().to_vec());
        let batch = with(&mock).pull(&scoped(&["GitHub.com.", "-evil.example", "empty.example"])).await.unwrap();
        assert!(batch.complete && !batch.truncated, "every account of the scope's domains read");
        assert_eq!(batch.items.len(), 2);
        let a = &batch.items[0];
        assert_eq!((a.external_id.clone(), a.label.as_str(), a.username.as_str(), a.password.as_str()), (alice_id(), "GitHub", "alice@example.com", "gh-pa55-SECRET"));
        assert_eq!(a.urls, vec!["https://github.com/".to_owned(), "https://gist.github.com/".to_owned()]);
        assert_eq!((a.kind, a.external_hash.clone()), (SecretKind::Password, item_hash(SALT, a)));
        assert!(!a.external_id.contains("alice"), "an id never carries the username");
        let b = &batch.items[1];
        assert_eq!((b.label.as_str(), b.password.as_str(), b.urls.clone()), ("github.com", "bot-SECRET", vec!["https://github.com/".to_owned()]));
        let args: Vec<Vec<String>> = mock.runs().into_iter().map(|run| run.args).collect();
        assert_eq!(args, vec![vec!["pw", "list", "empty.example", "-j"], vec!["pw", "list", "github.com", "-j"], vec!["pw", "get", "github.com", "alice@example.com", "-j"], vec!["pw", "get", "github.com", "bot", "-j"]], "never `-evil…` nor `-rf` on an argument list");
        mock.assert_never_in_args("SECRET");

        // The scope's deny list still holds.
        let mock = installed();
        mock.push_ok(LIST_GH.as_bytes().to_vec());
        mock.push_ok(GET_ALICE.as_bytes().to_vec());
        mock.push_ok(GET_BOT.as_bytes().to_vec());
        let req = PullRequest { scope: VaultSourceScope { allow_domains: vec!["github.com".into()], deny_domains: vec!["gist.github.com".into()], ..Default::default() }, ..pull_req(&[]) };
        let batch = with(&mock).pull(&req).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.password.as_str()).collect::<Vec<_>>(), vec!["bot-SECRET"]);
    }

    #[tokio::test]
    async fn bridge_pull_without_domains_reads_nothing_and_deletes_nothing() {
        let mock = installed();
        let batch = with(&mock).pull(&pull_req(&[])).await.unwrap();
        assert!(batch.items.is_empty() && !batch.complete && !batch.truncated);
        assert!(mock.runs().is_empty());

        // An export file seeds the domains; never complete then.
        let path = temp_file("seed.csv", b"Title,URL,Username,Password\nGH,https://github.com/login,a,p\nX,not a url,b,q\n");
        let mock = installed();
        mock.push_ok(br#"{"results":[],"status":0}"#.to_vec());
        let batch = with(&mock).pull(&pull_req(&[("export_path", path.to_str().unwrap())])).await.unwrap();
        assert!(batch.items.is_empty() && !batch.complete);
        assert_eq!(mock.runs().into_iter().map(|run| run.args).collect::<Vec<_>>(), vec![vec!["pw", "list", "github.com", "-j"]]);
    }

    #[test]
    fn failures_classify_by_their_code_first_and_never_carry_text() {
        let out = |stdout: &str, stderr: &str| CliOutput { status: 1, stdout: Zeroizing::new(stdout.as_bytes().to_vec()), stderr: Zeroizing::new(stderr.as_bytes().to_vec()), truncated: false };
        let cases: Vec<(CliOutput, bool, SyncError)> = vec![
            // A structured code wins over the words around it.
            (out(r#"{"error":{"code":"not_found"}}"#, "Item not found in iCloud Keychain"), true, SyncError::NotFound),
            (out("", r#"{"error":"Item not in your Keychain","status":3,"results":[]}"#), true, SyncError::NotFound),
            (out("", NOT_RUNNING), false, SyncError::Locked),
            (out("", r#"{"error":"Unexpected response from extension","status":100}"#), false, SyncError::Locked),
            (out("", r#"{"error":"Duplicate item found","status":7}"#), false, SyncError::Provider("apw_duplicate".into())),
            (out("", r#"{"error":"Operation not permitted","status":1}"#), false, SyncError::NeedsPermission),
            // Keychain words count only when unlocking unattended.
            (out("", "SecKeychainSearchCopyNext: The specified item could not be found in the keychain."), true, SyncError::Locked),
            (out("", "SecKeychainSearchCopyNext: The specified item could not be found in the keychain."), false, SyncError::Provider("apw_failed".into())),
            (out("", "keychain: User interaction is not allowed."), true, SyncError::NeedsPermission),
            (out("", "Item not found in iCloud Keychain"), true, SyncError::NotFound),
            // A bare 404 (a port, a version) is no answer.
            (out("", "daemon listening on 127.0.0.1:4040"), false, SyncError::Provider("apw_failed".into())),
            (out("", "boom: password=hunter2-SECRET"), false, SyncError::Provider("apw_failed".into())),
        ];
        for (output, unattended, want) in cases {
            let err = classify(&output, unattended);
            assert_eq!(err, want, "{}", String::from_utf8_lossy(&output.stderr));
            assert!(!format!("{err} {err:?}").contains("hunter2") && !format!("{err}").contains("Keychain"));
        }
    }

    #[tokio::test]
    async fn bridge_runs_that_fail_map_to_fixed_errors() {
        let cases: Vec<(Result<CliOutput, CliError>, SyncError)> = vec![
            (apw_error(NOT_RUNNING), SyncError::Locked),
            (Err(CliError::TimedOut), SyncError::TimedOut),
            (Err(CliError::NotFound("/Users/someone/bin/apw".into())), SyncError::Unavailable("apw_not_installed".into())),
            (Ok(CliOutput::new(0, b"not json at all".to_vec())), SyncError::Provider("unreadable_output".into())),
            (Ok(CliOutput::new(0, br#"{"results":[]}"#.to_vec())), SyncError::Provider("unreadable_output".into())),
            (Ok(CliOutput { truncated: true, ..CliOutput::new(0, LIST_GH.as_bytes().to_vec()) }), SyncError::Provider("apw_output_too_large".into())),
        ];
        for (answer, want) in cases {
            let mock = installed();
            mock.push(answer);
            let err = with(&mock).pull(&scoped(&["github.com"])).await.unwrap_err();
            assert_eq!(err, want);
            assert!(!format!("{err:?}").contains("someone"));
        }
    }

    #[tokio::test]
    async fn settings_are_read_and_bounded() {
        // Whole on this OS: `/opt/...` names no drive on Windows.
        let whole = |unix: &str| if cfg!(windows) { format!("C:{}", unix.replace('/', "\\")) } else { unix.to_owned() };
        let apw = whole("/opt/tools/apw");
        let mock = Arc::new(MockCommandRunner::new().installed(&apw));
        mock.push_ok(br#"{"results":[],"status":0}"#.to_vec());
        let req = PullRequest { settings: map(&[("apw_bin", &apw), ("profile_dir", "/tmp/profile"), ("unattended_unlock", "1")]), ..scoped(&["github.com"]) };
        with(&mock).pull(&req).await.unwrap();
        let run = mock.runs().pop().unwrap();
        assert_eq!(run.program, apw);
        assert_eq!(run.env_keys, vec![UNLOCK_SERVICE_ENV.to_owned(), PROFILE_DIR_ENV.to_owned()]);
        let whole_but_refused = ["/bin/sh", "/tmp/apwx", "/opt/tools/apw-bridge", "/opt/../tmp/apw"].map(whole);
        for bin in ["rm", "../apw", "apw/../../sh", "tools/apw"].into_iter().chain(whole_but_refused.iter().map(String::as_str)) {
            assert_eq!(with(&mock).pull(&pull_req(&[("apw_bin", bin)])).await.unwrap_err(), SyncError::Invalid("apw_bin".into()), "{bin}");
        }
        assert_eq!(with(&mock).pull(&pull_req(&[("mode", "weird")])).await.unwrap_err(), SyncError::Invalid("mode".into()));
        // Whole, whatever folder the bridge starts in; one already whole as it is.
        let profile = |dir: &str| read_settings(&map(&[("profile_dir", dir)])).unwrap().profile_dir.unwrap();
        let kept = std::env::temp_dir().join("profile");
        assert_eq!(profile(kept.to_str().unwrap()), kept.to_str().unwrap());
        let relative = profile("profiles/apw");
        assert!(Path::new(&relative).is_absolute() && Path::new(&relative).ends_with("profiles/apw"), "{relative}");
        #[cfg(unix)]
        assert_eq!(profile("~/apw"), PathBuf::from(std::env::var_os("HOME").unwrap()).join("apw").to_str().unwrap());
        for off in ["off", "false", "0", ""] {
            assert!(!read_settings(&map(&[("unattended_unlock", off)])).unwrap().unattended);
        }
        for on in ["on", "TRUE", "1"] {
            assert!(read_settings(&map(&[("unattended_unlock", on)])).unwrap().unattended);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let open = temp_file("apw", b"#!/bin/sh\n");
            std::fs::set_permissions(open.parent().unwrap(), std::fs::Permissions::from_mode(0o777)).unwrap();
            assert!(!bin_ok(open.to_str().unwrap()), "a folder others write is refused");
            std::fs::set_permissions(open.parent().unwrap(), std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(bin_ok(open.to_str().unwrap()));
        }
    }

    #[test]
    fn ids_and_arguments_are_bounded() {
        let tag = account_tag(SALT, "a:b");
        assert_eq!(tag.len(), 24);
        assert_ne!(tag, account_tag(b"other", "a:b"), "keyed");
        assert_eq!(account_id(SALT, "github.com", "a:b"), format!("apw:github.com:{tag}"));
        assert_eq!(domain_arg("https://WWW.Example.com/login").as_deref(), Some("www.example.com"));
        assert_eq!(domain_arg("Example.COM.").as_deref(), Some("example.com"));
        for bad in ["-example.com", "localhost", "exa mple.com", ""] {
            assert_eq!(domain_arg(bad), None, "{bad}");
        }
        assert!(arg_ok("alice@example.com") && !arg_ok("-rf") && !arg_ok("a\nb") && !arg_ok(""));
    }

    #[tokio::test]
    async fn a_push_is_refused_as_read_only_and_never_runs_apw() {
        let path = temp_file("push.csv", CSV.as_bytes());
        let modes: [&[(&str, &str)]; 3] = [&[], &[("mode", "bridge"), ("unattended_unlock", "on")], &[("mode", "export"), ("export_path", path.to_str().unwrap())]];
        let created = alice().with(|i| i.external_id = String::new());
        let changed = alice().with(|i| i.password = "rotated-SECRET-pw".into());
        for settings in modes {
            let mock = installed();
            let adapter = with(&mock);
            assert!(!adapter.writes_back(&map(settings)), "{settings:?}");
            for req in [
                push_req(WritebackOp::Upsert, created.clone(), None, &ItemField::ALL, settings),
                push_req(WritebackOp::Upsert, changed.clone(), Some(alice().external_hash.clone()), &[ItemField::Password], settings),
                push_req(WritebackOp::Delete, alice(), Some(alice().external_hash.clone()), &[], settings),
            ] {
                assert_eq!(adapter.push(&req).await.unwrap_err(), SyncError::ReadOnly, "{settings:?}");
            }
            assert!(mock.runs().is_empty(), "apw is never run to write: {settings:?}");
        }
        // Through the registry, refused before the adapter is asked.
        let mock = installed();
        let mut registry = ProviderRegistry::empty();
        registry.register(Box::new(with(&mock)));
        let req = push_req(WritebackOp::Upsert, changed, None, &[ItemField::Password], &[]);
        assert_eq!(registry.push(SyncLocality::MachinePool, VaultProvider::ApplePasswords, &req).await.unwrap_err(), SyncError::ReadOnly);
        assert!(mock.runs().is_empty());
    }

    fn get_answer(username: &str) -> Vec<u8> {
        format!(r#"{{"results":[{{"username":"{username}","domain":"many.example","password":"pw-{username}-SECRET"}}],"status":0}}"#).into_bytes()
    }

    #[tokio::test]
    async fn skipped_accounts_never_make_a_pull_complete() {
        // 65 accounts at one domain: 64 read, the rest left out.
        let names: Vec<String> = (0..ACCOUNTS_MOST + 1).map(|n| format!("user{n}")).collect();
        let list = format!(r#"{{"results":[{}],"status":0}}"#, names.iter().map(|n| format!(r#"{{"username":"{n}","domain":"many.example"}}"#)).collect::<Vec<_>>().join(","));
        let mock = installed();
        mock.push_ok(list.into_bytes());
        for name in names.iter().take(ACCOUNTS_MOST) {
            mock.push_ok(get_answer(name));
        }
        let batch = with(&mock).pull(&scoped(&["many.example"])).await.unwrap();
        assert_eq!(batch.items.len(), ACCOUNTS_MOST);
        assert!(batch.truncated && !batch.complete, "an account left out is never taken as deleted");
        assert_eq!(mock.runs().len(), 1 + ACCOUNTS_MOST);

        // Listed, then gone when read: the rest kept, never complete.
        let mock = installed();
        mock.push_ok(LIST_GH.as_bytes().to_vec());
        mock.push(apw_error(NO_RESULTS));
        mock.push_ok(GET_BOT.as_bytes().to_vec());
        let batch = with(&mock).pull(&scoped(&["github.com"])).await.unwrap();
        assert_eq!(batch.items.iter().map(|i| i.password.as_str()).collect::<Vec<_>>(), vec!["bot-SECRET"]);
        assert!(!batch.complete && !batch.truncated);
    }

    #[tokio::test]
    async fn a_pull_stops_at_its_budget_and_skips_a_domain_that_fails_alone() {
        // Out of time: stops cleanly with what it has, never complete.
        let mock = installed();
        let batch = with(&mock).with_pull_budget(Duration::ZERO).pull(&scoped(&["github.com", "other.example"])).await.unwrap();
        assert!(batch.items.is_empty() && batch.truncated && !batch.complete);
        assert!(mock.runs().is_empty());

        // One domain refused (bad request): skipped, the others read.
        let invalid = r#"{"error":"Invalid parameter provided","status":2,"results":[]}"#;
        let mock = installed();
        mock.push(apw_error(invalid));
        mock.push_ok(LIST_GH.as_bytes().to_vec());
        mock.push_ok(GET_ALICE.as_bytes().to_vec());
        mock.push_ok(GET_BOT.as_bytes().to_vec());
        let batch = with(&mock).pull(&scoped(&["github.com", "a.example"])).await.unwrap();
        assert_eq!(batch.items.len(), 2);
        assert!(!batch.complete && !batch.truncated, "a skipped domain is never taken as emptied");

        // Every domain failing alone is the pull's answer, not an empty batch.
        let mock = installed();
        mock.push(apw_error(invalid));
        assert_eq!(with(&mock).pull(&scoped(&["a.example"])).await.unwrap_err(), SyncError::Provider("apw_invalid_request".into()));

        // A locked bridge stops the pull, whatever was read.
        let mock = installed();
        mock.push_ok(br#"{"results":[],"status":0}"#.to_vec());
        mock.push(apw_error(NOT_RUNNING));
        assert_eq!(with(&mock).pull(&scoped(&["a.example", "github.com"])).await.unwrap_err(), SyncError::Locked);
        // A timed-out one too.
        let mock = installed();
        mock.push(Err(CliError::TimedOut));
        assert_eq!(with(&mock).pull(&scoped(&["a.example", "github.com"])).await.unwrap_err(), SyncError::TimedOut);
    }

    const CSV: &str = "\u{feff}Title,URL,Username,Password,Notes,OTPAuth\r\n\"Example, Inc.\",https://example.com/login,alice,\"pa\"\"ss,word\",\"line one\nline two\",otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Example\r\nRouter,http://192.168.1.1,admin,router-SECRET,,\r\nDup,https://dup.example,u,p1,,\nDup,https://dup.example,u,p2,,\nNothing kept,https://none.example,n,,,\n";

    #[tokio::test]
    async fn export_csv_is_read_and_refuses_writes() {
        let items = parse_export(CSV.as_bytes(), SALT).unwrap();
        assert_eq!(items.len(), 4);
        let first = &items[0];
        assert_eq!((first.label.as_str(), first.username.as_str(), first.password.as_str()), ("Example, Inc.", "alice", "pa\"ss,word"));
        assert_eq!(first.notes.as_deref(), Some("line one\nline two"));
        assert_eq!(first.totp_uri.as_deref(), Some("otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Example"));
        assert_eq!(items[1].urls, vec!["http://192.168.1.1/".to_owned()]);
        assert!(items.iter().all(|i| i.external_id.starts_with("ap_") && i.external_hash == item_hash(SALT, i)));
        assert_ne!(items[2].external_id, items[3].external_id, "repeats get their own ids");
        assert_eq!(items[3].external_id, format!("{}-2", items[2].external_id));
        let again = parse_export(CSV.as_bytes(), SALT).unwrap();
        assert_eq!(items.iter().map(|i| &i.external_id).collect::<Vec<_>>(), again.iter().map(|i| &i.external_id).collect::<Vec<_>>(), "ids are stable");
        assert_ne!(parse_export(CSV.as_bytes(), b"other").unwrap()[0].external_id, items[0].external_id, "ids are keyed");

        let path = temp_file("export.csv", CSV.as_bytes());
        let settings = [("mode", "export"), ("export_path", path.to_str().unwrap())];
        let mock = installed();
        let batch = with(&mock).pull(&pull_req(&settings)).await.unwrap();
        assert!(batch.complete && batch.items.len() == 4);
        for op in [WritebackOp::Upsert, WritebackOp::Delete] {
            let item = items[0].clone();
            assert_eq!(with(&mock).push(&push_req(op, item.clone(), Some(item.external_hash.clone()), &[ItemField::Password], &settings)).await.unwrap_err(), SyncError::ReadOnly);
        }
        assert!(mock.runs().is_empty(), "export mode never runs the bridge");
        assert_eq!(with(&mock).pull(&pull_req(&[("mode", "export"), ("export_path", "/no/such.csv")])).await.unwrap_err(), SyncError::Unavailable("export_file_missing".into()));
        assert_eq!(parse_export(b"", SALT).unwrap_err(), SyncError::Provider("export_empty".into()), "an empty file is never an empty vault");
        assert_eq!(parse_export(b"\xEF\xBB\xBFTitle,URL,Username,Password,Notes,OTPAuth\r\n", SALT).unwrap_err(), SyncError::Provider("export_empty".into()), "nor is a header alone");
        assert_eq!(parse_export(b"Title,URL,Username,Password,Notes,OTPAuth\nPasskey,https://p.example,p,,,\n", SALT).unwrap_err(), SyncError::Provider("export_empty".into()), "nor passkeys alone");
        let header_only = temp_file("header.csv", b"Title,URL,Username,Password,Notes,OTPAuth\n");
        assert_eq!(with(&mock).pull(&pull_req(&[("mode", "export"), ("export_path", header_only.to_str().unwrap())])).await.unwrap_err(), SyncError::Provider("export_empty".into()));
        assert_eq!(parse_export(b"a,b\n1,2\n", SALT).unwrap_err(), SyncError::Provider("export_unrecognized".into()));
        assert_eq!(parse_export(b"Title,Password\n\"open,x\n", SALT).unwrap_err(), SyncError::Provider("export_unreadable".into()));
    }

    const CXF: &str = r#"{
        "version": {"major": 1, "minor": 0}, "exporterRpId": "apple.com", "exporterDisplayName": "Passwords", "timestamp": 1764583200,
        "accounts": [{
            "id": "acc1", "username": "", "email": "owner@example.com",
            "collections": [{"id": "col1", "title": "Family", "items": [{"item": "it1"}]}],
            "items": [
                {"id": "it1", "title": "Mail", "modifiedAt": 1764583200, "scope": {"urls": ["https://mail.example.com"]},
                 "credentials": [
                    {"type": "basic-auth", "username": {"fieldType": "string", "value": "dana"}, "password": {"fieldType": "concealed-string", "value": "mail-SECRET"}},
                    {"type": "totp", "secret": "JBSWY3DPEHPK3PXP", "period": 60, "digits": 8, "algorithm": "sha256", "issuer": "Mail Co"},
                    {"type": "note", "content": {"fieldType": "string", "value": "recovery codes in safe"}}]},
                {"id": "it2", "title": "Passkey", "credentials": [{"type": "passkey", "credentialId": "x"}]}
            ]
        }]
    }"#;

    const CXF_DRAFT: &str = r#"{"header": {"version": 0, "accounts": [{"id": "a", "collections": [{"title": "Shared", "items": [
        {"id": "d1", "title": "Wiki", "credentials": [{"type": "basic-auth", "urls": ["https://wiki.example"], "username": "eve", "password": "wiki-SECRET"}]}]}]}]}}"#;

    #[test]
    fn export_cxf_is_read_in_both_shapes() {
        let items = parse_export(CXF.as_bytes(), SALT).unwrap();
        assert_eq!(items.len(), 1, "a passkey alone is not kept");
        let mail = &items[0];
        assert_eq!((mail.external_id.as_str(), mail.label.as_str(), mail.username.as_str(), mail.password.as_str()), ("it1", "Mail", "dana", "mail-SECRET"));
        assert_eq!(mail.urls, vec!["https://mail.example.com/".to_owned()]);
        assert_eq!(mail.totp_uri.as_deref(), Some("otpauth://totp/Mail%20Co:dana?secret=JBSWY3DPEHPK3PXP&issuer=Mail%20Co&algorithm=SHA256&digits=8&period=60"));
        assert_eq!((mail.notes.as_deref(), mail.vault.as_deref(), mail.external_updated_at), (Some("recovery codes in safe"), Some("Family"), Some(1_764_583_200_000)));
        let draft = parse_export(CXF_DRAFT.as_bytes(), SALT).unwrap();
        assert_eq!(draft.len(), 1);
        assert_eq!((draft[0].external_id.as_str(), draft[0].vault.as_deref(), draft[0].urls.clone()), ("d1", Some("Shared"), vec!["https://wiki.example/".to_owned()]));
        assert_eq!(parse_export(br#"{"nothing": []}"#, SALT).unwrap_err(), SyncError::Provider("export_unrecognized".into()));
        // Nothing usable is never an empty vault.
        for empty in [r#"{"accounts": []}"#, r#"{"accounts": [{"id": "a", "items": []}]}"#, r#"{"accounts": [{"id": "a", "items": [{"id": "p", "title": "Passkey", "credentials": [{"type": "passkey"}]}]}]}"#] {
            assert_eq!(parse_export(empty.as_bytes(), SALT).unwrap_err(), SyncError::Provider("export_empty".into()), "{empty}");
        }
    }

    /// 60 rows, deflated by zlib at level 9 (a dynamic-Huffman block).
    const DYNAMIC: &str = "6dd6cb4edc501084e17d9ec504f7cdc766977d94a0041e00295640e22666103c7ee23e927b6a544b163f1ae97c72f5cdc3f1711d6e7f7d1f6e0febdbf3ddd33a5cdf1d0e1f2f6f7f861f2fc7f530fcbcb9fef67ebcfff2fbe1b88ec3fdf1f87ab8babc3c6c7f7d5d3fef9e5e1fd7cbc797bf0fcfc3fbffff300eaf1f17e3c5e7306420100809640b1659f644215192e896cc36ef89416224b12d69d1f6c4217192f8964c6dda93802448125b124becc904c944922913f13d69903492b42d71b33d99219949326f8985eec902c94292654bb4493d253ebeb0d7977c7e594e009c09a004d2808c654010813005920cb414083210e64012c2e205415082300a9216e6a92c086210a64192439b8b83a00761202445b4b144089210664212c5a4854250853016922ec2cb85200c61322469f85434146928a3a149c3e6a2a14843190d4d1aba9c7c1ecebe0ff403d16948d950b4a1cc86a60db1b2a16843990d4d1b5134146928a3a149636945439186321a9a34e6a56828d250464393c62c45439186321a9a349a150d451aca6868d298a26818d23046c39246b4a26148c3180d4b1a3e170d431ac66858d2f0f1643cced683ce47d2302d1a86348cd1b0a4a15e360c6d18b3616943a6b26168c3980deb368a86210d63342c69140c4318c66058c258b46018c23006c396fef30a86230c67303c61b4a96038c27006c3a52f77c17084e10c866b1fef82e108c3190cb7bedf2787c5d965414f0bef135e301c613883e1d157bc6038c27006c3a73ee425c351863319defa90970d471bce6c78da10291b8e369cd9f0b46145239046301a913496281a813482d108e9435e34026904a311da87bc6804d2084623facd39168d401ac168443f3bf5e4ec3cbb3be9e1d92f4f2f1a813482d188a90f79d108a4118c46f48fc65c34026904a311fd041d8b46208d6034a25fa1da6dfc03";
    /// One row, deflated (a fixed-Huffman block).
    const FIXED: &str = "0bc92cc949d5090df2d1092d4e2dca4bcc4dd509482c2e2ecf2f4ad1f1cb2f492dd6f10f09702c2dc9e00ac9ccabd4c928292928b6d2d72f0172f4522b12730b80ba4b74405cdd82721d1d2e00";

    fn sixty_rows() -> String {
        let mut csv = String::from("Title,URL,Username,Password,Notes,OTPAuth\n");
        for i in 0..60 {
            csv.push_str(&format!("Site{i},https://site{i}.example/login,user{i},pw-{}-x,,\n", i * 7919 % 1000));
        }
        csv
    }

    #[test]
    fn zipped_exports_unpack_stored_and_deflated() {
        let rows = sixty_rows();
        assert_eq!(&inflate(&unhex(DYNAMIC), rows.len()).unwrap()[..], rows.as_bytes());
        let tiny = b"Title,URL,Username,Password,Notes,OTPAuth\nTiny,https://tiny.example,t,tiny-pw,,\n";
        assert_eq!(&inflate(&unhex(FIXED), tiny.len()).unwrap()[..], &tiny[..]);
        assert!(inflate(&unhex(DYNAMIC), rows.len() - 1).is_none(), "never past its size");
        assert!(inflate(&unhex(DYNAMIC)[..100], rows.len()).is_none(), "a cut stream is refused");

        let deflated = parse_export(&zip_of("Passwords.csv", 8, &unhex(DYNAMIC), rows.len(), crc32(rows.as_bytes())), SALT).unwrap();
        assert_eq!(deflated.len(), 60);
        assert_eq!((deflated[59].label.as_str(), deflated[59].password.as_str()), ("Site59", format!("pw-{}-x", 59 * 7919 % 1000).as_str()));
        let stored = parse_export(&zip_of("export/index.cxf", 0, CXF.as_bytes(), CXF.len(), crc32(CXF.as_bytes())), SALT).unwrap();
        assert_eq!(stored[0].external_id, "it1");
        assert_eq!(parse_export(&zip_of("readme.txt", 0, b"hi", 2, crc32(b"hi")), SALT).unwrap_err(), SyncError::Provider("export_unrecognized".into()));
        assert_eq!(parse_export(&zip_of("a.csv", 12, b"xx", 2, 0), SALT).unwrap_err(), SyncError::Provider("export_unsupported".into()));
        // A flipped bit (stored or deflated) is refused, never imported.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(parse_export(&zip_of("index.cxf", 0, CXF.as_bytes(), CXF.len(), crc32(CXF.as_bytes()) ^ 1), SALT).unwrap_err(), SyncError::Provider("export_corrupt".into()));
        assert_eq!(parse_export(&zip_of("p.csv", 8, &unhex(DYNAMIC), rows.len(), 0), SALT).unwrap_err(), SyncError::Provider("export_corrupt".into()));
    }

    #[test]
    fn time_and_totp_helpers() {
        assert_eq!(rfc3339_ms("2026-12-01T10:00:00Z"), Some(1_796_119_200_000));
        assert_eq!(rfc3339_ms("2026-11-30T12:30:15.123+04:00"), Some(1_796_027_415_123));
        assert_eq!(rfc3339_ms("2026-13-01T00:00:00Z"), None);
        assert_eq!(rfc3339_ms("yesterday"), None);
        assert_eq!(millis_of(&serde_json::json!(1_764_583_200)), Some(1_764_583_200_000));
        assert_eq!(millis_of(&serde_json::json!(1_764_583_200_123i64)), Some(1_764_583_200_123));
        assert_eq!(normalize_totp("not a key!", "X", "y"), None);
        assert_eq!(normalize_totp("jbsw-y3dp-ehpk-3pxp", "", "").as_deref(), Some("otpauth://totp/Login?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(normalize_totp(" OTPAUTH://totp/x?secret=AAAA ", "X", "y").as_deref(), Some("OTPAUTH://totp/x?secret=AAAA"));
    }

    #[test]
    fn no_personal_keychain_name_and_no_keychain_dump() {
        let source = include_str!("apple_passwords.rs");
        for banned in [["rob", "ob-mac-login"].concat(), ["ar", "dud"].concat(), ["dump", "-keychain"].concat(), ["find-generic", "-password"].concat()] {
            assert!(!source.contains(&banned), "a personal or broad keychain call in the adapter");
        }
        assert!(source.contains(UNLOCK_KEYCHAIN_SERVICE));
    }

    #[test]
    fn nothing_printed_carries_a_value() {
        let item = alice();
        let shown = format!("{:?} {:?}", item, ApplePasswordsAdapter::default());
        assert!(!shown.contains("gh-pa55-SECRET") && !shown.contains("alice@example.com"), "{shown}");
        let caps = ApplePasswordsAdapter::default().capabilities();
        assert!(!caps.supports_writeback && caps.supports_machine_local && !caps.supports_hub_cloud && !caps.supports_jit);
        assert_eq!(caps.default_locality, SyncLocality::MachinePool);
    }
}
