//! KeePassXC (VS-2G): a `.kdbx` database read and written in pure Rust
//! (the `keepass` crate), with no CLI and no C library, on the owner's
//! machine alone.
//!
//! # Settings and credential
//!
//! - `database_path` (required to pull or push): the `.kdbx` file; a
//!   leading `~/` is the home folder.
//! - `keyfile_path` (optional): a key file on the machine; a leading `~/`
//!   is the home folder.
//! - `backup_count` (optional): `0` writes no `.pill.bak` before a save;
//!   anything else (or none) keeps one rotating backup.
//! - The credential: the master password as is, or a JSON object
//!   `{"password": "...", "keyfile_base64": "..."}`. An empty or absent
//!   password is no password (a key file alone opens the database); a key
//!   file in the credential is taken over `keyfile_path`.
//!
//! # Pull
//!
//! Every entry outside the recycle bin, its group path (`Work/Cloud`; the
//! root group's own name for an entry at the root) as its vault: `Title`,
//! `UserName`, `Password`, `URL` and the extra urls KeePassXC keeps
//! (`KP2A_URL*`, `URL_*`), the TOTP key (`otp`, or the older `TOTP Seed` and
//! `TOTP Settings`, or KeePass 2's `TimeOtp-*`) as an `otpauth://` URI, and
//! `Notes`. Every item in scope comes back (`complete`).
//!
//! # Push
//!
//! A patch under a sibling lock file (`<db>.pill.lock`): the database is
//! read again from disk, the entry's current revision checked against
//! `base_revision` (else a conflict, nothing written), only the changed
//! fields written (the entry's prior version appended to its history,
//! oldest first as KeePass keeps it, held to the database's
//! `HistoryMaxItems`, `-1` there being no limit; every other field, icon, tag
//! and auto-type setting as it was), then saved crash-safe: the file as read copied to
//! `<db>.pill.bak` and the new database written to a sibling temp file
//! (`0600`), both synced; the file on disk compared with the one read once
//! more, and only then the temp file renamed over it. A file changed on
//! disk while it was patched (KeePassXC, a sync service) is read again,
//! never written over. A delete moves the entry to the recycle bin
//! (removes it where the bin is off).
//!
//! Only KDBX 4 is written: a KDBX 3 (or KeePass 1) database is read alone,
//! its push refused [`SyncError::ReadOnly`] before anything else, never
//! converted; so is one with an attachment. A pull says which it is
//! ([`PullBatch::supports_writeback`]), so no change is taken here that could
//! never be written there.
//!
//! `keepass` saves KDBX 4.1 alone, so a 4.0 database is 4.1 once written
//! back: the same container, which KeePassXC reads whichever it is and
//! writes itself whenever an entry needs it. What a save leaves out, none of
//! it a secret: Meta's `MasterKeyChangeForceOnce`, a custom icon no picture
//! is kept for, and a field holding blanks alone (kept, empty).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use base64::Engine as _;
use keepass::config::DatabaseVersion;
use keepass::db::{Entry, EntryId, Group, GroupId, GroupRef, History, Times, Value};
use keepass::error::DatabaseOpenError;
use keepass::{Database, DatabaseKey, CURRENT_TARGET_DATABASE_VERSION};
use pill_proto::vault::{ItemField, SecretKind};
use zeroize::{Zeroize, Zeroizing};

use crate::*;

const TITLE: &str = "Title";
const USERNAME: &str = "UserName";
const PASSWORD: &str = "Password";
const URL: &str = "URL";
const NOTES: &str = "Notes";
/// KeePassXC's TOTP key: an `otpauth://` URI, or the KeeOTP plugin's
/// `key=..&size=..&step=..&otpHashMode=..` query.
const OTP: &str = "otp";
/// KeePassXC before 2.6: the key, and `period;digits` (`S` for Steam).
const LEGACY_SEED: &str = "TOTP Seed";
const LEGACY_SETTINGS: &str = "TOTP Settings";
/// KeePass 2.47 and later.
const KP2_SECRET_BASE32: &str = "TimeOtp-Secret-Base32";
const KP2_PERIOD: &str = "TimeOtp-Period";
const KP2_LENGTH: &str = "TimeOtp-Length";
const KP2_ALGORITHM: &str = "TimeOtp-Algorithm";
const TOTP_KEYS: [&str; 7] = [OTP, LEGACY_SEED, LEGACY_SETTINGS, KP2_SECRET_BASE32, KP2_PERIOD, KP2_LENGTH, KP2_ALGORITHM];
/// The recycle bin KeePassXC makes, by name where the database names none.
const RECYCLE_BIN_NAME: &str = "Recycle Bin";
/// KeePass's recycle bin icon.
const RECYCLE_BIN_ICON: usize = 43;
/// How long a push waits on another's lock, and how old a lock is taken as
/// left behind by a crash.
const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_STALE: Duration = Duration::from_secs(10 * 60);
/// How often a push reads the database again when it changed on disk while
/// it was patched.
const SAVE_ATTEMPTS: usize = 3;

/// KeePassXC's adapter: stateless, every call reads the database afresh.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeePassXcAdapter;

#[async_trait]
impl VaultSyncAdapter for KeePassXcAdapter {
    fn provider(&self) -> VaultProvider {
        VaultProvider::KeePassXc
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { supports_writeback: true, supports_jit: false, supports_hub_cloud: false, supports_machine_local: true, default_locality: SyncLocality::MachinePool }
    }

    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
        let caps = self.capabilities();
        let mut probe = ProviderProbe { provider: self.provider(), state: ProbeState::Ready, detail: None, supports_writeback: caps.supports_writeback, node: None };
        if ctx.on_hub || ctx.in_sandbox {
            probe.state = ProbeState::Unavailable;
            return probe;
        }
        let (state, detail) = probe_file(setting_path(&ctx.settings, "database_path").as_deref());
        probe.state = state;
        probe.detail = Some(detail.into());
        probe
    }

    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let req = req.clone();
        blocking(move || pull_now(&req)).await
    }

    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let req = req.clone();
        blocking(move || push_now(&req)).await
    }
}

/// What a probe says of the database file: the engine is compiled in, so
/// ready whether or not one is chosen, and the file is opened to tell
/// missing from not permitted (macOS guards `~/Documents`, iCloud Drive).
fn probe_file(path: Option<&Path>) -> (ProbeState, &'static str) {
    let Some(path) = path else { return (ProbeState::Ready, "select_kdbx_file") };
    if !path.is_absolute() {
        return (ProbeState::Missing, "database_path_not_absolute");
    }
    match File::open(path).and_then(|file| file.metadata()) {
        Ok(meta) if meta.is_file() => (ProbeState::Ready, "kdbx_found"),
        Ok(_) => (ProbeState::Missing, "kdbx_not_found"),
        // Windows opens no folder as a file, and calls that a denial.
        Err(_) if path.is_dir() => (ProbeState::Missing, "kdbx_not_found"),
        Err(err) => probe_open_error(err.kind()),
    }
}

/// A database file that would not open, as a probe says it.
fn probe_open_error(kind: io::ErrorKind) -> (ProbeState, &'static str) {
    match kind {
        io::ErrorKind::PermissionDenied => (ProbeState::NeedsPermission, "kdbx_needs_permission"),
        _ => (ProbeState::Missing, "kdbx_not_found"),
    }
}

/// Whether reading the file `path` failed for want of a permission. Not when
/// it is a folder: Windows denies reading one as a file, whoever asks, and no
/// permission given would change that.
fn not_permitted(path: &Path, err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied && !path.is_dir()
}

/// Runs `work` (a KDF, a file's read and write) off the async runtime.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, SyncError> + Send + 'static) -> Result<T, SyncError> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(SyncError::Provider("kdbx_task_failed".into())))
}

// --- Settings, keys and the file ---------------------------------------

/// A path setting, a leading `~/` made the home folder; none if unset.
fn setting_path(settings: &BTreeMap<String, String>, key: &str) -> Option<PathBuf> {
    let raw = settings.get(key)?.trim();
    if raw.is_empty() {
        return None;
    }
    let below_home = if raw == "~" { Some("") } else { raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) };
    if let Some(rest) = below_home {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|home| !home.is_empty()) {
            let mut path = PathBuf::from(home);
            if !rest.is_empty() {
                path.push(rest);
            }
            return Some(path);
        }
    }
    Some(PathBuf::from(raw))
}

/// The database's path: set, and absolute once `~/` is made the home folder.
fn database_path(settings: &BTreeMap<String, String>) -> Result<PathBuf, SyncError> {
    let path = setting_path(settings, "database_path").ok_or_else(|| SyncError::Invalid("database_path_required".into()))?;
    if !path.is_absolute() {
        return Err(SyncError::Invalid("database_path_not_absolute".into()));
    }
    Ok(path)
}

/// What opens the database: a password, a key file's bytes, or both.
/// Wiped when it goes.
struct KeyMaterial {
    password: Option<Zeroizing<String>>,
    keyfile: Option<Zeroizing<Vec<u8>>>,
}

impl KeyMaterial {
    /// A fresh key (the crate takes one by value, and wipes it).
    fn database_key(&self) -> Result<DatabaseKey, SyncError> {
        let mut key = DatabaseKey::new();
        if let Some(password) = &self.password {
            key = key.with_password(password);
        }
        if let Some(keyfile) = &self.keyfile {
            let mut reader: &[u8] = keyfile.as_slice();
            key = key.with_keyfile(&mut reader).map_err(|_| SyncError::BadCredential)?;
        }
        Ok(key)
    }
}

/// The credential as a JSON object.
#[derive(serde::Deserialize)]
struct CredentialJson {
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    keyfile_base64: Option<String>,
}

impl Drop for CredentialJson {
    fn drop(&mut self) {
        self.password.zeroize();
        self.keyfile_base64.zeroize();
    }
}

fn key_material(secrets: &SourceSecrets, settings: &BTreeMap<String, String>) -> Result<KeyMaterial, SyncError> {
    let mut password = None;
    let mut keyfile = None;
    if let Some(credential) = secrets.credential.as_ref() {
        let text: &str = credential;
        // JSON only with a key it names: a master password of `{}` stays one.
        let json = if text.trim_start().starts_with('{') { serde_json::from_str::<CredentialJson>(text).ok().filter(|json| json.password.is_some() || json.keyfile_base64.is_some()) } else { None };
        match json {
            Some(mut json) => {
                password = json.password.take().map(Zeroizing::new);
                if let Some(encoded) = json.keyfile_base64.take().map(Zeroizing::new).filter(|encoded| !encoded.trim().is_empty()) {
                    let bytes = base64::engine::general_purpose::STANDARD.decode(encoded.trim()).map_err(|_| SyncError::BadCredential)?;
                    keyfile = Some(Zeroizing::new(bytes));
                }
            }
            None => password = Some(Zeroizing::new(text.to_owned())),
        }
    }
    let password = password.filter(|password| !password.is_empty());
    if keyfile.is_none() {
        if let Some(path) = setting_path(settings, "keyfile_path") {
            let bytes = fs::read(&path).map_err(|err| match err.kind() {
                io::ErrorKind::NotFound => SyncError::Unavailable("keyfile_not_found".into()),
                _ if not_permitted(&path, &err) => SyncError::NeedsPermission,
                _ => SyncError::Provider("keyfile_unreadable".into()),
            })?;
            keyfile = Some(Zeroizing::new(bytes));
        }
    }
    if password.is_none() && keyfile.is_none() {
        return Err(SyncError::BadCredential);
    }
    Ok(KeyMaterial { password, keyfile })
}

fn read_database_file(path: &Path) -> Result<Vec<u8>, SyncError> {
    fs::read(path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => SyncError::Unavailable("kdbx_not_found".into()),
        _ if not_permitted(path, &err) => SyncError::NeedsPermission,
        _ => SyncError::Provider("kdbx_unreadable".into()),
    })
}

/// The database in `bytes`, decrypted: a wrong password or key file is a
/// bad credential, anything else unreadable a corrupt file.
fn open_database(bytes: &[u8], keys: &KeyMaterial) -> Result<Database, SyncError> {
    let version = DatabaseVersion::parse(bytes).map_err(|_| SyncError::Provider("corrupt_kdbx".into()))?;
    // KDBX 3 has no keyed header check: a wrong key shows first as a
    // payload that does not decrypt.
    let kdbx3 = matches!(version, DatabaseVersion::KDB3(_));
    Database::parse(bytes, keys.database_key()?).map_err(|err| match err {
        // A wrong key, or a key file that is none: the credential's fault.
        DatabaseOpenError::Key(_) => SyncError::BadCredential,
        DatabaseOpenError::Cryptography(_) if kdbx3 => SyncError::BadCredential,
        DatabaseOpenError::UnsupportedVersion => SyncError::Provider("unsupported_kdbx_version".into()),
        _ => SyncError::Provider("corrupt_kdbx".into()),
    })
}

// --- Reading entries ----------------------------------------------------

/// The recycle bin's id as the database names it (none: found by name).
fn recycle_bin_id(db: &Database) -> Option<String> {
    db.meta.recyclebin_uuid.filter(|uuid| !uuid.is_nil()).map(|uuid| uuid.to_string())
}

/// Whether `group`, `depth` below the root, is the recycle bin.
fn is_recycle_bin(group: &Group, depth: usize, bin: Option<&str>) -> bool {
    match bin {
        Some(bin) => group.id().to_string() == bin,
        None => depth == 1 && group.name == RECYCLE_BIN_NAME,
    }
}

/// The vault of an entry in a group: the root's own name at the root, else
/// the path below it.
fn child_vault(parent: Option<&str>, depth: usize, child: &Group) -> Option<String> {
    match (depth, parent) {
        (0, _) | (_, None) => Some(child.name.clone()),
        (_, Some(parent)) => Some(format!("{parent}/{}", child.name)),
    }
}

fn root_vault(root: &Group) -> Option<String> {
    Some(root.name.clone()).filter(|name| !name.trim().is_empty())
}

/// Every entry outside the recycle bin, with its vault.
fn walk(group: &GroupRef<'_>, vault: Option<&str>, depth: usize, bin: Option<&str>, visit: &mut dyn FnMut(&Entry, Option<&str>)) {
    for entry in group.entries() {
        visit(&entry, vault);
    }
    for child in group.groups() {
        if is_recycle_bin(&child, depth + 1, bin) {
            continue;
        }
        let child_vault = child_vault(vault, depth, &child);
        walk(&child, child_vault.as_deref(), depth + 1, bin, visit);
    }
}

fn text(entry: &Entry, key: &str) -> String {
    entry.get(key).unwrap_or_default().to_owned()
}

/// Whether a field holds one of an entry's extra urls.
fn is_extra_url_key(key: &str) -> bool {
    key.starts_with("KP2A_URL") || key.starts_with("URL_")
}

/// Extra url fields in KeePassXC's order: `KP2A_URL`, `KP2A_URL_1`, `_2`, ..
/// then `URL_*`.
fn extra_url_keys(entry: &Entry) -> Vec<String> {
    let mut keys: Vec<String> = entry.fields.keys().filter(|key| is_extra_url_key(key)).cloned().collect();
    keys.sort_by_cached_key(|key| {
        let (family, rest) = match key.strip_prefix("KP2A_URL") {
            Some(rest) => (0u8, rest.trim_start_matches('_')),
            None => (1u8, key.strip_prefix("URL_").unwrap_or(key.as_str())),
        };
        let number = if rest.is_empty() { 0 } else { rest.parse::<u64>().unwrap_or(u64::MAX) };
        (family, number, key.clone())
    });
    keys
}

/// An entry's urls in KeePassXC's order, each once, with the first field that
/// holds it.
fn url_fields(entry: &Entry) -> Vec<(String, String)> {
    let mut urls: Vec<(String, String)> = Vec::new();
    for key in std::iter::once(URL.to_owned()).chain(extra_url_keys(entry)) {
        let Some(url) = entry.get(&key).map(str::trim).filter(|url| !url.is_empty()) else { continue };
        if !urls.iter().any(|(_, known)| known == url) {
            let url = url.to_owned();
            urls.push((key, url));
        }
    }
    urls
}

fn entry_urls(entry: &Entry) -> Vec<String> {
    url_fields(entry).into_iter().map(|(_, url)| url).collect()
}

/// Percent-encoded as an `otpauth://` label or query value.
fn percent_encode(text: &str) -> String {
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

/// A TOTP key's base32, spaces and dashes out, upper case.
fn clean_base32(secret: &str) -> String {
    secret.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_uppercase()
}

/// An `otpauth://totp/` URI as KeePassXC writes one.
fn totp_uri_of(title: &str, username: &str, secret: &str, period: u32, digits: u32, algorithm: Option<&str>, steam: bool) -> String {
    let issuer = if title.trim().is_empty() { "KeePassXC" } else { title.trim() };
    let account = if username.trim().is_empty() { "none" } else { username.trim() };
    let mut uri = format!("otpauth://totp/{}:{}?secret={}&period={period}&digits={digits}&issuer={}", percent_encode(issuer), percent_encode(account), percent_encode(&clean_base32(secret)), percent_encode(issuer));
    if let Some(algorithm) = algorithm {
        uri.push_str("&algorithm=");
        uri.push_str(algorithm);
    }
    if steam {
        uri.push_str("&encoder=steam");
    }
    uri
}

fn is_otpauth(text: &str) -> bool {
    text.get(..10).is_some_and(|scheme| scheme.eq_ignore_ascii_case("otpauth://"))
}

/// `%XX` escapes read back (as a query's values are).
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = if bytes[at] == b'%' { text.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok()) } else { None };
        match escaped {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The KeeOTP plugin's `otp` (`key=..&size=..&step=..&otpHashMode=..`) as
/// an `otpauth://` URI; none without a key.
fn keeotp_uri(title: &str, username: &str, query: &str) -> Option<String> {
    let mut secret = None;
    let (mut digits, mut period, mut algorithm) = (6u32, 30u32, None);
    for (name, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        let value = percent_decode(value.trim());
        match name.trim() {
            "key" => secret = Some(Zeroizing::new(value)),
            "size" => digits = value.parse::<u32>().ok().filter(|digits| (1..=10).contains(digits)).unwrap_or(6),
            "step" => period = value.parse::<u32>().ok().filter(|period| *period > 0).unwrap_or(30),
            "otpHashMode" => {
                algorithm = match value.to_ascii_lowercase().as_str() {
                    "sha256" => Some("SHA256"),
                    "sha512" => Some("SHA512"),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    let secret = secret.filter(|secret| !secret.trim().is_empty())?;
    Some(totp_uri_of(title, username, &secret, period, digits, algorithm, false))
}

/// An entry's TOTP key as an `otpauth://` URI, from whichever fields hold it.
fn entry_totp(entry: &Entry) -> Option<String> {
    let title = entry.get(TITLE).unwrap_or_default();
    let username = entry.get(USERNAME).unwrap_or_default();
    let field = |key: &str| entry.get(key).map(str::trim).filter(|value| !value.is_empty());
    if let Some(otp) = field(OTP) {
        if is_otpauth(otp) {
            return Some(otp.to_owned());
        }
        // KeeOTP's query; anything else KeePassXC reads as no TOTP either.
        return keeotp_uri(title, username, otp);
    }
    if let Some(seed) = field(LEGACY_SEED) {
        if is_otpauth(seed) {
            return Some(seed.to_owned());
        }
        let settings = field(LEGACY_SETTINGS).unwrap_or("30;6");
        let mut parts = settings.split(';').map(str::trim);
        let period = parts.next().and_then(|period| period.parse::<u32>().ok()).filter(|period| *period > 0).unwrap_or(30);
        let (digits, steam) = match parts.next() {
            Some("S") | Some("s") => (5, true),
            Some(digits) => (digits.parse::<u32>().ok().filter(|digits| (1..=10).contains(digits)).unwrap_or(6), false),
            None => (6, false),
        };
        return Some(totp_uri_of(title, username, seed, period, digits, None, steam));
    }
    if let Some(secret) = field(KP2_SECRET_BASE32) {
        let period = field(KP2_PERIOD).and_then(|period| period.parse::<u32>().ok()).filter(|period| *period > 0).unwrap_or(30);
        let digits = field(KP2_LENGTH).and_then(|digits| digits.parse::<u32>().ok()).filter(|digits| (1..=10).contains(digits)).unwrap_or(6);
        let algorithm = match field(KP2_ALGORITHM).map(str::to_ascii_uppercase).as_deref() {
            Some("HMAC-SHA-256") => Some("SHA256"),
            Some("HMAC-SHA-512") => Some("SHA512"),
            _ => None,
        };
        return Some(totp_uri_of(title, username, secret, period, digits, algorithm, false));
    }
    None
}

/// An entry as Pill keeps it, with its revision (the keyed fingerprint:
/// a `.kdbx` keeps no revision of its own).
fn entry_item(entry: &Entry, vault: Option<&str>, salt: &[u8]) -> ExternalItem {
    let mut item = ExternalItem::new(entry.id().to_string(), text(entry, TITLE));
    item.kind = SecretKind::Password;
    item.vault = vault.map(str::to_owned);
    item.username = text(entry, USERNAME);
    item.password = text(entry, PASSWORD);
    item.urls = entry_urls(entry);
    item.totp_uri = entry_totp(entry);
    item.notes = Some(text(entry, NOTES)).filter(|notes| !notes.is_empty());
    item.external_updated_at = entry.times.last_modification.map(|time| time.and_utc().timestamp_millis());
    item.external_hash = item_hash(salt, &item);
    item
}

fn pull_now(req: &PullRequest) -> Result<PullBatch, SyncError> {
    let path = database_path(&req.settings)?;
    let keys = key_material(&req.secrets, &req.settings)?;
    let bytes = read_database_file(&path)?;
    let db = open_database(&bytes, &keys)?;
    let bin = recycle_bin_id(&db);
    let salt: &[u8] = &req.secrets.salt;
    let mut items = Vec::new();
    let root = root_vault(&db.root());
    walk(&db.root(), root.as_deref(), 0, bin.as_deref(), &mut |entry, vault| {
        let item = entry_item(entry, vault, salt);
        if scope_takes(&req.scope, &item) {
            items.push(item);
        }
    });
    Ok(PullBatch { items, complete: true, supports_writeback: Some(writable(&db)), ..Default::default() })
}

// --- Finding and patching entries ---------------------------------------

/// An entry found, and its vault.
struct Found {
    id: EntryId,
    vault: Option<String>,
}

/// The entry with id `id` outside the recycle bin.
fn find_entry(group: &GroupRef<'_>, id: &str, vault: Option<&str>, depth: usize, bin: Option<&str>) -> Option<Found> {
    if let Some(id) = group.entry_ids().find(|entry| entry.to_string().eq_ignore_ascii_case(id)) {
        return Some(Found { id, vault: vault.map(str::to_owned) });
    }
    for child in group.groups() {
        if is_recycle_bin(&child, depth + 1, bin) {
            continue;
        }
        let child_vault = child_vault(vault, depth, &child);
        let found = find_entry(&child, id, child_vault.as_deref(), depth + 1, bin);
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The group straight below `parent` that `matches` takes.
fn child_group(db: &Database, parent: GroupId, matches: impl Fn(&Group) -> bool) -> Option<GroupId> {
    let parent = db.group(parent)?;
    let found = parent.groups().find(|child| matches(child)).map(|child| child.id());
    found
}

/// Which new fields the database protects in memory.
#[derive(Clone, Copy)]
struct Protection {
    title: bool,
    username: bool,
    password: bool,
    url: bool,
    notes: bool,
}

impl Protection {
    fn of(db: &Database) -> Protection {
        match &db.meta.memory_protection {
            Some(mp) => Protection { title: mp.protect_title, username: mp.protect_username, password: true, url: mp.protect_url, notes: mp.protect_notes },
            None => Protection { title: false, username: false, password: true, url: false, notes: false },
        }
    }
}

/// `text` without the characters XML 1.0 has no way to write (a form feed, an
/// escape, U+FFFE): with one in it, KeePassXC opens none of the database.
fn xml_text(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}')).collect()
}

/// Sets a field, kept protected or not as it was (a new one as `protect`
/// says); the old value wiped.
///
/// Unprotected, it is in the file's XML as it is, less what XML cannot hold
/// ([`xml_text`]); protected, it is base64 there, and kept whole.
fn set_text(entry: &mut Entry, key: &str, value: &str, protect: bool) {
    let protect = match entry.fields.get(key) {
        Some(Value::Protected(_)) => true,
        Some(Value::Unprotected(_)) => false,
        _ => protect,
    };
    let value = if protect { Value::protected(value) } else { Value::unprotected(xml_text(value)) };
    if let Some(Value::Unprotected(mut old)) = entry.fields.insert(key.to_owned(), value) {
        old.zeroize();
    }
}

fn remove_field(entry: &mut Entry, key: &str) {
    if let Some(Value::Unprotected(mut old)) = entry.fields.remove(key) {
        old.zeroize();
    }
}

/// Writes the item's urls (as Pill keeps them: normalized, at most
/// [`URLS_MOST`]), each field left as it is, key and text, unless Pill had its
/// url and has let it go since. So every url Pill never had stays, whatever it
/// sent ([`UrlsHad::among`]): one it could not read, one longer than
/// [`URL_BYTES_MOST`], one past the first [`URLS_MOST`] a pull carries. An
/// extra field that is no text is left too.
///
/// A url Pill added that a field left says already, in whatever way, is that
/// one. Any other goes where one went, `URL` first, then as a new
/// `KP2A_URL_n`. With none to put there, an entry whose `URL` went has the next
/// url Pill holds as its own, whether Pill had it before or not. One left past
/// what a pull carries changes fields with one Pill does not hold
/// ([`move_held_up`]).
fn set_urls(entry: &mut Entry, urls: &[String], protect: bool, had: UrlsHad<'_>) {
    let form = |url: &str| crate::normalize_url(url).unwrap_or_else(|| url.to_owned());
    let urls: Vec<&str> = urls.iter().map(|url| url.trim()).filter(|url| !url.is_empty()).collect();
    let held: BTreeSet<String> = urls.iter().map(|url| form(url)).collect();
    let before = entry_urls(entry);
    let had = had.among(&before.iter().map(String::as_str).collect::<Vec<_>>());
    let had: BTreeSet<String> = before.into_iter().zip(had).filter_map(|(url, had)| had.map(|_| url)).collect();
    if !entry.fields.contains_key(URL) {
        set_text(entry, URL, "", protect);
    }
    let had_url = entry.get(URL).is_some_and(|url| !url.trim().is_empty());
    // What the fields kept say, and those that take another url, in order.
    let mut there: BTreeSet<String> = BTreeSet::new();
    let mut free: Vec<String> = Vec::new();
    let mut next: Option<String> = None;
    for key in std::iter::once(URL.to_owned()).chain(extra_url_keys(entry)) {
        let Some(url) = entry.get(&key).map(str::trim) else { continue };
        let had = had.contains(url);
        if url.is_empty() || had && !held.contains(&form(url)) {
            free.push(key);
            continue;
        }
        there.insert(url.to_owned());
        // Written another way, it is the same url, whether Pill had it or not.
        // One too long to be carried stands for none Pill holds.
        if crate::url_fits(url) {
            there.insert(form(url));
        }
        if key != URL && crate::url_fits(url) && held.contains(&form(url)) {
            next.get_or_insert(key);
        }
    }
    let url_went = had_url && free.first().is_some_and(|key| key == URL);
    let mut free = free.into_iter();
    let mut next_number = 1;
    for url in urls {
        if !there.insert(form(url)) {
            continue;
        }
        let key = free.next().unwrap_or_else(|| loop {
            let key = format!("KP2A_URL_{next_number}");
            next_number += 1;
            if !entry.fields.contains_key(&key) {
                break key;
            }
        });
        set_text(entry, &key, url, protect);
    }
    for key in free {
        if key != URL {
            remove_field(entry, &key);
        } else if url_went {
            let url = next.as_deref().map(|next| text(entry, next)).unwrap_or_default();
            set_text(entry, URL, &url, protect);
            if let Some(next) = &next {
                remove_field(entry, next);
            }
        }
    }
    move_held_up(entry, &held);
}

/// Has each url Pill holds (`held`, normalized) in a field among those a pull
/// carries, by changing fields with one it does not hold
/// ([`url_to_move_up`]) or one said twice, every value kept as it was. Never
/// with `URL`, the entry's own, which KeePassXC opens.
fn move_held_up(entry: &mut Entry, held: &BTreeSet<String>) {
    loop {
        let there = url_fields(entry);
        let own = there.iter().position(|(key, _)| key == URL);
        let Some((past, spare)) = url_to_move_up(&there.iter().map(|(_, url)| url.as_str()).collect::<Vec<_>>(), held, own) else { return };
        let (past, spare) = (&there[past].0, &there[spare].0);
        if let (Some(up), Some(down)) = (entry.fields.remove(past), entry.fields.remove(spare)) {
            entry.fields.insert(spare.clone(), up);
            entry.fields.insert(past.clone(), down);
        }
    }
}

fn set_totp(entry: &mut Entry, uri: Option<&str>) {
    for key in TOTP_KEYS {
        remove_field(entry, key);
    }
    if let Some(uri) = uri.map(str::trim).filter(|uri| !uri.is_empty()) {
        set_text(entry, OTP, uri, true);
    }
}

/// Writes the named fields of `item` on `entry`, and nothing else.
fn patch_entry(entry: &mut Entry, item: &ExternalItem, fields: &[ItemField], protect: Protection, had: UrlsHad<'_>) {
    for field in fields {
        match field {
            ItemField::Label => set_text(entry, TITLE, &item.label, protect.title),
            ItemField::Username => set_text(entry, USERNAME, &item.username, protect.username),
            ItemField::Password => set_text(entry, PASSWORD, &item.password, protect.password),
            ItemField::Urls => set_urls(entry, &item.urls, protect.url, had),
            ItemField::TotpUri => set_totp(entry, item.totp_uri.as_deref()),
            ItemField::Notes => set_text(entry, NOTES, item.notes.as_deref().unwrap_or_default(), protect.notes),
            ItemField::Unknown => {}
        }
    }
}

/// What applying a push came to: an answer with nothing to save, or one
/// once the database is saved.
enum Step {
    Answer(PushOutcome),
    Save(PushOutcome),
}

fn applied(item: &ExternalItem) -> PushOutcome {
    PushOutcome::Applied { external_id: item.external_id.clone(), new_hash: item.external_hash.clone(), updated_at: item.external_updated_at }
}

/// A group or entry just found or made that is not there: never expected,
/// and never a panic with the owner's database open.
fn inconsistent() -> SyncError {
    SyncError::Provider("kdbx_inconsistent".into())
}

/// The group a new entry goes in, and its vault: its vault's path below the
/// root (made where missing), or the root.
fn target_group(db: &mut Database, vault: Option<&str>, bin: Option<&str>) -> Result<(GroupId, Option<String>), SyncError> {
    let mut at = db.root().id();
    let mut at_vault = root_vault(&db.root());
    // A group's name is in the XML too.
    let vault = vault.map(xml_text).unwrap_or_default();
    let vault = vault.trim();
    if vault.is_empty() {
        return Ok((at, at_vault));
    }
    if vault.eq_ignore_ascii_case(db.root().name.trim()) {
        return Ok((at, at_vault));
    }
    for (depth, name) in vault.split('/').map(str::trim).filter(|name| !name.is_empty()).enumerate() {
        let child = match child_group(db, at, |child| child.name == name) {
            Some(child) => child,
            None => {
                let mut parent = db.group_mut(at).ok_or_else(inconsistent)?;
                let mut made = parent.add_group();
                made.name = name.to_owned();
                made.id()
            }
        };
        let group = db.group(child).ok_or_else(inconsistent)?;
        if is_recycle_bin(&group, depth + 1, bin) {
            return Err(SyncError::Invalid("vault_is_recycle_bin".into()));
        }
        at_vault = child_vault(at_vault.as_deref(), depth, &group);
        at = child;
    }
    Ok((at, at_vault))
}

fn create(db: &mut Database, req: &PushRequest, salt: &[u8], bin: Option<&str>) -> Result<Step, SyncError> {
    let protect = Protection::of(db);
    let (group, vault) = target_group(db, req.item.vault.as_deref(), bin)?;
    let mut group = db.group_mut(group).ok_or_else(inconsistent)?;
    let mut entry = group.add_entry();
    // None yet, as KeePassXC writes a new entry.
    entry.history = None;
    patch_entry(&mut entry, &req.item, &ItemField::ALL, protect, req.urls_had());
    Ok(Step::Save(applied(&entry_item(&entry, vault.as_deref(), salt))))
}

fn update(db: &mut Database, req: &PushRequest, salt: &[u8], bin: Option<&str>) -> Result<Step, SyncError> {
    let protect = Protection::of(db);
    let history_most = db.meta.history_max_items;
    let root = root_vault(&db.root());
    let found = find_entry(&db.root(), req.item.external_id.trim(), root.as_deref(), 0, bin).ok_or(SyncError::NotFound)?;
    let mut entry = db.entry_mut(found.id).ok_or(SyncError::NotFound)?;
    let entry: &mut Entry = &mut entry;
    let current = entry_item(entry, found.vault.as_deref(), salt);
    if req.base_revision.as_ref().is_some_and(|base| *base != current.external_hash) {
        return Ok(Step::Answer(PushOutcome::Conflict { upstream: current }));
    }
    let before = entry.clone();
    let fields: Vec<ItemField> = req.changed.iter().copied().collect();
    patch_entry(entry, &req.item, &fields, protect, req.urls_had());
    // Unchanged as Pill reads it (an absent field written empty): nothing
    // to save, no version to keep. The fingerprint takes urls in any order, but
    // a pull carries the first alone: one moved up among them is a change.
    if entry_item(entry, found.vault.as_deref(), salt).external_hash == current.external_hash && entry_urls(entry) == entry_urls(&before) {
        return Ok(Step::Answer(applied(&current)));
    }
    keep_in_history(entry, before, history_most);
    entry.times.last_modification = Some(Times::now());
    Ok(Step::Save(applied(&entry_item(entry, found.vault.as_deref(), salt))))
}

/// Appends `earlier` to the entry's history, which KeePass keeps oldest
/// first (KeePassXC drops from the front past `HistoryMaxItems`), held to
/// `most` versions when the database sets it (`-1`: KeePassXC's "unlimited",
/// none ever dropped). `keepass`'s
/// `History::add_entry` puts each at the front, so the history is rebuilt
/// newest first.
fn keep_in_history(entry: &mut Entry, mut earlier: Entry, most: Option<isize>) {
    earlier.history = None;
    let older: Vec<Entry> = entry.history.take().map(|history| history.get_entries().clone()).unwrap_or_default();
    let dropped = match most.and_then(|most| usize::try_from(most).ok()) {
        Some(most) if most > 0 => (older.len() + 1).saturating_sub(most),
        _ => 0,
    };
    let mut history = History::default();
    history.add_entry(earlier);
    for kept in older.into_iter().skip(dropped).rev() {
        history.add_entry(kept);
    }
    entry.history = Some(history);
}

fn delete(db: &mut Database, req: &PushRequest, salt: &[u8], bin: Option<&str>) -> Result<Step, SyncError> {
    let id = req.item.external_id.trim();
    if id.is_empty() {
        return Err(SyncError::Invalid("external_id_required".into()));
    }
    let root = root_vault(&db.root());
    let found = find_entry(&db.root(), id, root.as_deref(), 0, bin).ok_or(SyncError::NotFound)?;
    let entry = db.entry(found.id).ok_or(SyncError::NotFound)?;
    let current = entry_item(&entry, found.vault.as_deref(), salt);
    if req.base_revision.as_ref().is_some_and(|base| *base != current.external_hash) {
        return Ok(Step::Answer(PushOutcome::Conflict { upstream: current }));
    }
    let now = Times::now();
    if db.meta.recyclebin_enabled == Some(false) {
        db.entry_mut(found.id).ok_or(SyncError::NotFound)?.remove();
        db.deleted_objects.insert(found.id.uuid(), Some(now));
    } else {
        let named = bin.and_then(|bin| db.iter_all_groups().find(|group| group.id().to_string() == bin).map(|group| group.id()));
        let bin = match named {
            Some(id) => id,
            None => {
                let by_name = if bin.is_none() { child_group(db, db.root().id(), |group| group.name == RECYCLE_BIN_NAME) } else { None };
                let id = match by_name {
                    Some(id) => id,
                    None => {
                        let mut root = db.root_mut();
                        let mut made = root.add_group();
                        made.name = RECYCLE_BIN_NAME.to_owned();
                        made.set_icon_builtin(RECYCLE_BIN_ICON);
                        made.enable_autotype = Some(false);
                        made.enable_searching = Some(false);
                        made.id()
                    }
                };
                // Named now, as KeePassXC knows its bin by id alone.
                db.meta.recyclebin_enabled = Some(true);
                db.meta.recyclebin_uuid = Some(id.uuid());
                db.meta.recyclebin_changed = Some(now);
                id
            }
        };
        let mut entry = db.entry_mut(found.id).ok_or(SyncError::NotFound)?;
        entry.move_to(bin).map_err(|_| inconsistent())?;
        entry.times.location_changed = Some(now);
    }
    Ok(Step::Save(PushOutcome::Applied { external_id: current.external_id.clone(), new_hash: String::new(), updated_at: None }))
}

fn apply(db: &mut Database, req: &PushRequest) -> Result<Step, SyncError> {
    let salt: &[u8] = &req.secrets.salt;
    let bin = recycle_bin_id(db);
    match req.op {
        WritebackOp::Upsert if req.item.external_id.trim().is_empty() => create(db, req, salt, bin.as_deref()),
        WritebackOp::Upsert => update(db, req, salt, bin.as_deref()),
        WritebackOp::Delete => delete(db, req, salt, bin.as_deref()),
    }
}

// --- Saving -------------------------------------------------------------

/// `<db><suffix>` beside the database.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// A new file only its owner reads (`0600`), refused if one is there.
fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn write_error(err: io::Error) -> SyncError {
    match err.kind() {
        io::ErrorKind::PermissionDenied => SyncError::NeedsPermission,
        _ => SyncError::Provider("kdbx_write_failed".into()),
    }
}

/// A sibling temp file written whole and synced, waiting to be renamed
/// over its target; removed if it never is.
struct Prepared {
    temp: PathBuf,
    committed: bool,
}

impl Prepared {
    fn write(target: &Path, bytes: &[u8]) -> Result<Prepared, SyncError> {
        static NONCE: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_nanos()).unwrap_or_default();
        let prepared = Prepared { temp: sibling(target, &format!(".pill.tmp.{}.{nanos:x}{:x}", std::process::id(), NONCE.fetch_add(1, Ordering::Relaxed))), committed: false };
        let mut file = create_private(&prepared.temp).map_err(write_error)?;
        file.write_all(bytes).and_then(|()| file.sync_all()).map_err(write_error)?;
        Ok(prepared)
    }

    /// Renamed over `target` (whole or not at all), the folder synced.
    fn commit(mut self, target: &Path) -> Result<(), SyncError> {
        fs::rename(&self.temp, target).map_err(write_error)?;
        self.committed = true;
        sync_folder(target);
        Ok(())
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temp);
        }
    }
}

/// `bytes` put at `target` whole or not at all.
fn replace_atomically(target: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    Prepared::write(target, bytes)?.commit(target)
}

/// The folder holding `path` synced, so a rename in it survives a crash
/// (where the OS can: Unix).
fn sync_folder(path: &Path) {
    #[cfg(unix)]
    {
        if let Some(Ok(folder)) = path.parent().map(File::open) {
            let _ = folder.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Whether the database is written back: KDBX 4 alone (an older one is the
/// owner's to convert), of a minor version `keepass` saves, with no
/// attachment, and with every earlier version of an entry under that entry's
/// own id, as KeePassXC writes them: one under another's is the owner's to put
/// right there, never risked in a save (vendor/keepass/PILL.md). What a pull says of the file
/// ([`PullBatch::supports_writeback`]) and what a push goes by are this one
/// reading.
fn writable(db: &Database) -> bool {
    let saved = match (&db.config.version, &CURRENT_TARGET_DATABASE_VERSION) {
        (DatabaseVersion::KDB4(minor), DatabaseVersion::KDB4(most)) => minor <= most,
        _ => false,
    };
    let own_history = |entry: &Entry| entry.history.as_ref().is_none_or(|history| history.get_entries().iter().all(|earlier| earlier.id() == entry.id()));
    saved && db.num_attachments() == 0 && db.iter_all_entries().all(|entry| own_history(&entry))
}

/// A push's hold on the database: `<db>.pill.lock`, made new, removed when
/// it goes. One left by a crash is taken once it is stale.
struct SaveLock {
    path: PathBuf,
}

impl SaveLock {
    fn take(database: &Path) -> Result<SaveLock, SyncError> {
        let path = sibling(database, ".pill.lock");
        let started = Instant::now();
        loop {
            match create_private(&path) {
                Ok(mut file) => {
                    let _ = writeln!(file, "{}", std::process::id());
                    return Ok(SaveLock { path });
                }
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                    let stale = fs::metadata(&path).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > LOCK_STALE);
                    if stale {
                        let _ = fs::remove_file(&path);
                    }
                    if started.elapsed() > LOCK_WAIT {
                        return Err(SyncError::Provider("kdbx_busy".into()));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(err) => return Err(write_error(err)),
            }
        }
    }
}

impl Drop for SaveLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn push_now(req: &PushRequest) -> Result<PushOutcome, SyncError> {
    let path = database_path(&req.settings)?;
    // The file itself, so a link to it stays a link.
    let path = fs::canonicalize(&path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => SyncError::Unavailable("kdbx_not_found".into()),
        io::ErrorKind::PermissionDenied => SyncError::NeedsPermission,
        _ => SyncError::Provider("kdbx_unreadable".into()),
    })?;
    let keys = key_material(&req.secrets, &req.settings)?;
    let backup = !req.settings.get("backup_count").is_some_and(|count| count.trim() == "0");
    let _lock = SaveLock::take(&path)?;
    for _ in 0..SAVE_ATTEMPTS {
        let read = read_database_file(&path)?;
        let mut db = open_database(&read, &keys)?;
        // Before any conflict: one that can never be written is no question
        // for the owner to settle.
        if !writable(&db) {
            return Err(SyncError::ReadOnly);
        }
        let outcome = match apply(&mut db, req)? {
            Step::Answer(outcome) => return Ok(outcome),
            Step::Save(outcome) => outcome,
        };
        // 4.0 to 4.1, the one minor version `keepass` saves; never from KDBX 3.
        db.upgrade().map_err(|_| SyncError::ReadOnly)?;
        let mut saved = Vec::new();
        db.save(&mut saved, keys.database_key()?).map_err(|_| SyncError::Provider("kdbx_save_failed".into()))?;
        drop(db);
        // Everything slow (writes, syncs) first, so the file on disk is
        // compared with the one read just before the rename.
        let prepared = Prepared::write(&path, &saved)?;
        if backup {
            replace_atomically(&sibling(&path, ".pill.bak"), &read)?;
        }
        // Changed on disk while it was patched (KeePassXC, a sync service):
        // read again, never written over.
        if read_database_file(&path)? != read {
            continue;
        }
        prepared.commit(&path)?;
        return Ok(outcome);
    }
    Err(SyncError::Provider("kdbx_changed_while_saving".into()))
}

#[cfg(test)]
mod tests {
    use keepass::config::{DatabaseConfig, KdfConfig};
    use keepass::db::{AutoType, AutoTypeAssociation, GroupMut};

    use super::*;

    const SALT: &[u8] = b"kpx-test-salt";
    const PASSWORD_A: &str = "correct horse battery staple";

    /// A folder of its own, removed when it goes.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Scratch {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("pill-kpx-{}-{nanos:x}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn names(&self) -> BTreeSet<String> {
            fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A KDBX 4 config with a quick KDF (a test's database, not a real one).
    fn quick_config() -> DatabaseConfig {
        let mut config = DatabaseConfig::default();
        config.kdf_config = KdfConfig::Aes { rounds: 100 };
        config
    }

    fn put(entry: &mut Entry, key: &str, value: &str) {
        entry.fields.insert(key.to_owned(), if key == PASSWORD || key == OTP { Value::protected(value) } else { Value::unprotected(value) });
    }

    /// A login made in `group`, `more` fields beside its own.
    fn login(group: &mut GroupMut<'_>, title: &str, username: &str, password: &str, url: &str, more: &[(&str, &str)]) -> EntryId {
        let mut entry = group.add_entry();
        entry.history = None;
        for (key, value) in [(TITLE, title), (USERNAME, username), (PASSWORD, password), (URL, url), (NOTES, "")].iter().chain(more) {
            put(&mut entry, key, value);
        }
        entry.id()
    }

    /// The fixture: entries at the root, in `Work` and `Work/Cloud`, with
    /// TOTP keys in each of the three forms, extras Pill does not read, and
    /// one in the recycle bin.
    fn fixture_db() -> Database {
        let mut db = Database::with_config(quick_config());
        let mut root = db.root_mut();
        root.name = "Passwords".into();
        let github = login(
            &mut root,
            "GitHub",
            "alice",
            "gh-pass",
            "https://github.com/login",
            &[(OTP, "otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"), ("KP2A_URL_1", "https://gist.github.com"), ("Recovery code", "keep-me")],
        );
        let mut github = root.entry_mut(github).unwrap();
        github.tags = vec!["dev".into()];
        github.set_protected("Backup PIN", "4321");

        let mut work = root.add_group();
        work.name = "Work".into();
        login(&mut work, "Jira", "bob", "jira-pass", "https://jira.example.com", &[(LEGACY_SEED, "jbsw y3dp ehpk 3pxp"), (LEGACY_SETTINGS, "60;8")]);
        login(&mut work, "Dropbox", "frank", "dropbox-pass", "https://www.dropbox.com", &[(OTP, "key=JBSWY3DPEHPK3PXP%3D&size=8&step=60&otpHashMode=sha256")]);
        let mut cloud = work.add_group();
        cloud.name = "Cloud".into();
        login(&mut cloud, "AWS", "root", "aws-pass", "https://console.aws.amazon.com", &[(KP2_SECRET_BASE32, "JBSWY3DPEHPK3PXP"), (KP2_ALGORITHM, "HMAC-SHA-256"), (NOTES, "root account")]);
        login(&mut cloud, "Steam", "carol", "steam-pass", "https://store.steampowered.com", &[(LEGACY_SEED, "JBSWY3DPEHPK3PXP"), (LEGACY_SETTINGS, "30;S")]);

        let mut bin = root.add_group();
        bin.name = RECYCLE_BIN_NAME.into();
        login(&mut bin, "Old bank", "dave", "bank-pass", "https://bank.example", &[]);
        let bin = bin.id().uuid();
        db.meta.recyclebin_enabled = Some(true);
        db.meta.recyclebin_uuid = Some(bin);
        db
    }

    /// The entry titled `title`, wherever it is.
    fn titled(db: &Database, title: &str) -> Entry {
        let found = db.iter_all_entries().find(|entry| entry.get(TITLE) == Some(title)).map(|entry| entry.clone());
        found.unwrap_or_else(|| panic!("no entry titled {title}"))
    }

    fn id_of(db: &Database, title: &str) -> EntryId {
        titled(db, title).id()
    }

    /// The titles in the group named `group`.
    fn titles_in(db: &Database, group: &str) -> Vec<String> {
        let found = db.iter_all_groups().find(|kept| kept.name == group).map(|kept| kept.entries().map(|entry| text(&entry, TITLE)).collect());
        found.unwrap_or_else(|| panic!("no group named {group}"))
    }

    /// The database's XML as its file holds it: what KeePassXC reads.
    fn inner_xml(path: &Path) -> String {
        String::from_utf8(Database::get_xml(&mut File::open(path).unwrap(), DatabaseKey::new().with_password(PASSWORD_A)).unwrap()).unwrap()
    }

    fn save_db(db: &Database, path: &Path, key: DatabaseKey) {
        let mut bytes = Vec::new();
        db.save(&mut bytes, key).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn open_db(path: &Path, key: DatabaseKey) -> Database {
        Database::open(&mut File::open(path).unwrap(), key).unwrap()
    }

    fn settings(db: &Path) -> BTreeMap<String, String> {
        BTreeMap::from([("database_path".to_owned(), db.display().to_string())])
    }

    fn secrets(credential: Option<&str>) -> SourceSecrets {
        SourceSecrets { salt: Zeroizing::new(SALT.to_vec()), credential: credential.map(|text| Zeroizing::new(text.to_owned())) }
    }

    fn pull_req(db: &Path, credential: Option<&str>) -> PullRequest {
        PullRequest { source_id: "vs_kpx".into(), settings: settings(db), secrets: secrets(credential), ..Default::default() }
    }

    fn push_req(db: &Path, op: WritebackOp, item: ExternalItem, base: Option<String>, changed: &[ItemField]) -> PushRequest {
        PushRequest { source_id: "vs_kpx".into(), op, item, base_revision: base, changed: changed.iter().copied().collect(), urls_given: None, secrets: secrets(Some(PASSWORD_A)), settings: settings(db) }
    }

    /// The fixture saved under the password.
    fn fixture(scratch: &Scratch) -> PathBuf {
        let path = scratch.file("vault.kdbx");
        save_db(&fixture_db(), &path, DatabaseKey::new().with_password(PASSWORD_A));
        path
    }

    async fn pull_all(db: &Path) -> Vec<ExternalItem> {
        let batch = KeePassXcAdapter.pull(&pull_req(db, Some(PASSWORD_A))).await.unwrap();
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.supports_writeback, Some(true));
        batch.items
    }

    fn by_label<'a>(items: &'a [ExternalItem], label: &str) -> &'a ExternalItem {
        items.iter().find(|item| item.label == label).unwrap_or_else(|| panic!("{label} pulled"))
    }

    #[tokio::test]
    async fn probe_says_where_it_runs_and_whether_the_file_is_there() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let probe = |on_hub: bool, in_sandbox: bool, settings: BTreeMap<String, String>| ProbeContext { on_hub, in_sandbox, os: "linux".into(), settings };
        let adapter = KeePassXcAdapter;
        assert_eq!(adapter.probe(&probe(true, false, settings(&db))).await.state, ProbeState::Unavailable, "never on the hub");
        assert_eq!(adapter.probe(&probe(false, true, settings(&db))).await.state, ProbeState::Unavailable, "never in a sandbox");
        let none = adapter.probe(&probe(false, false, BTreeMap::new())).await;
        assert_eq!((none.state, none.detail.as_deref()), (ProbeState::Ready, Some("select_kdbx_file")));
        assert!(none.supports_writeback);
        let found = adapter.probe(&probe(false, false, settings(&db))).await;
        assert_eq!((found.state, found.detail.as_deref()), (ProbeState::Ready, Some("kdbx_found")));
        let missing = adapter.probe(&probe(false, false, settings(&scratch.file("nope.kdbx")))).await;
        assert_eq!((missing.state, missing.detail.as_deref()), (ProbeState::Missing, Some("kdbx_not_found")));
        let relative = adapter.probe(&probe(false, false, BTreeMap::from([("database_path".to_owned(), "vault.kdbx".to_owned())]))).await;
        assert_eq!((relative.state, relative.detail.as_deref()), (ProbeState::Missing, Some("database_path_not_absolute")));
        assert_eq!(probe_file(Some(scratch.0.as_path())), (ProbeState::Missing, "kdbx_not_found"), "a folder is no database");
    }

    #[test]
    fn a_file_that_will_not_open_is_missing_or_needs_permission() {
        // The mapping alone: a test run as root opens a `chmod 000` file.
        assert_eq!(probe_open_error(io::ErrorKind::PermissionDenied), (ProbeState::NeedsPermission, "kdbx_needs_permission"));
        assert_eq!(probe_open_error(io::ErrorKind::NotFound), (ProbeState::Missing, "kdbx_not_found"));
    }

    /// Windows denies reading a folder as a file; asking for a permission
    /// would send its owner after one that changes nothing.
    #[tokio::test]
    async fn a_folder_for_a_file_is_never_a_permission_to_ask_for() {
        let scratch = Scratch::new();
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&scratch.0, Some(PASSWORD_A))).await, Err(SyncError::Provider("kdbx_unreadable".into())));
        let mut req = pull_req(&fixture(&scratch), Some(PASSWORD_A));
        req.settings.insert("keyfile_path".into(), scratch.0.display().to_string());
        assert_eq!(KeePassXcAdapter.pull(&req).await, Err(SyncError::Provider("keyfile_unreadable".into())));
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(not_permitted(&scratch.file("vault.kdbx"), &denied) && !not_permitted(&scratch.0, &denied));
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder() {
        let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) else { return };
        let settings = BTreeMap::from([("database_path".to_owned(), "~/Sync/vault.kdbx".to_owned())]);
        assert_eq!(setting_path(&settings, "database_path"), Some(PathBuf::from(home).join("Sync/vault.kdbx")));
        assert_eq!(setting_path(&BTreeMap::from([("database_path".to_owned(), "  ".to_owned())]), "database_path"), None);
        assert_eq!(database_path(&BTreeMap::from([("database_path".to_owned(), "vault.kdbx".to_owned())])), Err(SyncError::Invalid("database_path_not_absolute".into())));
    }

    #[tokio::test]
    async fn pull_reads_groups_as_vaults_totp_keys_and_skips_the_recycle_bin() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let items = pull_all(&db).await;
        let labels: BTreeSet<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, BTreeSet::from(["GitHub", "Jira", "Dropbox", "AWS", "Steam"]), "the recycle bin's entry is left out");

        let github = by_label(&items, "GitHub");
        assert_eq!(github.vault.as_deref(), Some("Passwords"), "the root's own name");
        assert_eq!((github.username.as_str(), github.password.as_str()), ("alice", "gh-pass"));
        assert_eq!(github.urls, vec!["https://github.com/login".to_owned(), "https://gist.github.com".to_owned()]);
        assert_eq!(github.totp_uri.as_deref(), Some("otpauth://totp/GitHub:alice?secret=JBSWY3DPEHPK3PXP&issuer=GitHub"));
        assert_eq!(github.notes, None);
        assert_eq!(github.kind, SecretKind::Password);
        assert_eq!(github.external_id.len(), 36, "a hyphenated uuid");
        assert_eq!(github.external_id, github.external_id.to_ascii_lowercase());
        assert_eq!(github.external_hash, item_hash(SALT, github));
        assert!(github.external_updated_at.is_some());

        let jira = by_label(&items, "Jira");
        assert_eq!(jira.vault.as_deref(), Some("Work"));
        assert_eq!(jira.totp_uri.as_deref(), Some("otpauth://totp/Jira:bob?secret=JBSWY3DPEHPK3PXP&period=60&digits=8&issuer=Jira"));
        let dropbox = by_label(&items, "Dropbox");
        assert_eq!(dropbox.totp_uri.as_deref(), Some("otpauth://totp/Dropbox:frank?secret=JBSWY3DPEHPK3PXP%3D&period=60&digits=8&issuer=Dropbox&algorithm=SHA256"), "KeeOTP's query, not a seed");
        let aws = by_label(&items, "AWS");
        assert_eq!(aws.vault.as_deref(), Some("Work/Cloud"));
        assert_eq!(aws.notes.as_deref(), Some("root account"));
        assert_eq!(aws.totp_uri.as_deref(), Some("otpauth://totp/AWS:root?secret=JBSWY3DPEHPK3PXP&period=30&digits=6&issuer=AWS&algorithm=SHA256"));
        let steam = by_label(&items, "Steam");
        assert_eq!(steam.totp_uri.as_deref(), Some("otpauth://totp/Steam:carol?secret=JBSWY3DPEHPK3PXP&period=30&digits=5&issuer=Steam&encoder=steam"));

        // The same file pulls the same revisions.
        let again = pull_all(&db).await;
        assert_eq!(by_label(&again, "AWS").external_hash, aws.external_hash);
    }

    #[tokio::test]
    async fn pull_keeps_to_the_scope() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let mut req = pull_req(&db, Some(PASSWORD_A));
        req.scope = VaultSourceScope { vaults: vec!["work/cloud".into()], ..Default::default() };
        let batch = KeePassXcAdapter.pull(&req).await.unwrap();
        let labels: BTreeSet<&str> = batch.items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, BTreeSet::from(["AWS", "Steam"]));
        req.scope = VaultSourceScope { allow_domains: vec!["github.com".into()], ..Default::default() };
        let batch = KeePassXcAdapter.pull(&req).await.unwrap();
        assert_eq!(batch.items.iter().map(|item| item.label.as_str()).collect::<Vec<_>>(), vec!["GitHub"]);
    }

    #[tokio::test]
    async fn pull_opens_with_a_password_a_key_file_or_both() {
        let scratch = Scratch::new();
        let keyfile = scratch.file("vault.keyx");
        fs::write(&keyfile, b"a key file's own bytes, any length at all").unwrap();
        let keyfile_key = || DatabaseKey::new().with_keyfile(&mut File::open(&keyfile).unwrap()).unwrap();

        // A key file alone: no credential, or an empty password.
        let only_keyfile = scratch.file("keyfile.kdbx");
        save_db(&fixture_db(), &only_keyfile, keyfile_key());
        let mut req = pull_req(&only_keyfile, None);
        req.settings.insert("keyfile_path".into(), keyfile.display().to_string());
        assert_eq!(KeePassXcAdapter.pull(&req).await.unwrap().items.len(), 5);
        req.secrets = secrets(Some(r#"{"password": ""}"#));
        assert_eq!(KeePassXcAdapter.pull(&req).await.unwrap().items.len(), 5);
        // The key file in the credential, over none set.
        req.settings.remove("keyfile_path");
        let encoded = base64::engine::general_purpose::STANDARD.encode(fs::read(&keyfile).unwrap());
        req.secrets = secrets(Some(&format!(r#"{{"keyfile_base64": "{encoded}"}}"#)));
        assert_eq!(KeePassXcAdapter.pull(&req).await.unwrap().items.len(), 5);

        // Both: a password and a key file.
        let both = scratch.file("both.kdbx");
        save_db(&fixture_db(), &both, keyfile_key().with_password(PASSWORD_A));
        let mut req = pull_req(&both, Some(&format!(r#"{{"password": "{PASSWORD_A}"}}"#)));
        req.settings.insert("keyfile_path".into(), keyfile.display().to_string());
        assert_eq!(KeePassXcAdapter.pull(&req).await.unwrap().items.len(), 5);
        // Without the key file, refused.
        req.settings.remove("keyfile_path");
        assert_eq!(KeePassXcAdapter.pull(&req).await, Err(SyncError::BadCredential));
        // A key file set but missing.
        req.settings.insert("keyfile_path".into(), scratch.file("gone.keyx").display().to_string());
        assert_eq!(KeePassXcAdapter.pull(&req).await, Err(SyncError::Unavailable("keyfile_not_found".into())));
    }

    #[tokio::test]
    async fn pull_refuses_a_wrong_password_a_missing_file_and_a_corrupt_one() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&db, Some("wrong"))).await, Err(SyncError::BadCredential));
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&db, None)).await, Err(SyncError::BadCredential), "no key at all");
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&scratch.file("gone.kdbx"), Some(PASSWORD_A))).await, Err(SyncError::Unavailable("kdbx_not_found".into())));
        let corrupt = scratch.file("corrupt.kdbx");
        fs::write(&corrupt, b"not a keepass database at all").unwrap();
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&corrupt, Some(PASSWORD_A))).await, Err(SyncError::Provider("corrupt_kdbx".into())));
        let unset = PullRequest { secrets: secrets(Some(PASSWORD_A)), ..Default::default() };
        assert_eq!(KeePassXcAdapter.pull(&unset).await, Err(SyncError::Invalid("database_path_required".into())));
    }

    #[tokio::test]
    async fn push_patches_only_the_changed_field_and_keeps_a_backup() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let original = fs::read(&db).unwrap();
        let github = by_label(&pull_all(&db).await, "GitHub").clone();
        let before = titled(&open_db(&db, DatabaseKey::new().with_password(PASSWORD_A)), "GitHub");

        // Every field differs in the request; only the password is named.
        let mut sent = github.clone();
        sent.password = "new-gh-pass".into();
        sent.label = "Not written".into();
        sent.notes = Some("not written either".into());
        sent.urls = vec![];
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        let PushOutcome::Applied { external_id, new_hash, .. } = outcome else { panic!("not applied") };
        assert_eq!(external_id, github.external_id);

        let pulled = pull_all(&db).await;
        let after = by_label(&pulled, "GitHub");
        assert_eq!(after.password, "new-gh-pass");
        assert_eq!(after.external_hash, new_hash, "the new revision is the one a pull reads");
        assert_eq!((after.label.as_str(), after.notes.as_deref(), after.urls.clone(), after.totp_uri.clone()), ("GitHub", None, github.urls.clone(), github.totp_uri.clone()));

        let entry = titled(&open_db(&db, DatabaseKey::new().with_password(PASSWORD_A)), "GitHub");
        assert_eq!(entry.get("Recovery code"), Some("keep-me"), "a custom field kept");
        assert!(entry.fields["Backup PIN"].is_protected() && entry.get("Backup PIN") == Some("4321"), "a protected custom field kept, protected");
        assert_eq!(entry.tags, before.tags);
        assert!(entry.fields[PASSWORD].is_protected(), "the password stays protected");
        let history = entry.history.as_ref().expect("the earlier version kept");
        assert_eq!(history.get_entries().len(), 1);
        assert_eq!(history.get_entries()[0].get_password(), Some("gh-pass"));

        // The file as it was, kept beside; nothing else left behind.
        assert_eq!(fs::read(sibling(&db, ".pill.bak")).unwrap(), original);
        assert_eq!(scratch.names(), BTreeSet::from(["vault.kdbx".to_owned(), "vault.kdbx.pill.bak".to_owned()]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&db).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(sibling(&db, ".pill.bak")).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[tokio::test]
    async fn history_is_kept_oldest_first_within_the_database_limit() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        fixture.meta.history_max_items = Some(2);
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        for (n, password) in ["pw-1", "pw-2", "pw-3"].into_iter().enumerate() {
            let github = by_label(&pull_all(&path).await, "GitHub").clone();
            let sent = github.clone().with(|item| item.password = password.into());
            KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();
            let entry = titled(&open_db(&path, DatabaseKey::new().with_password(PASSWORD_A)), "GitHub");
            let versions: Vec<String> = entry.history.as_ref().unwrap().get_entries().iter().map(|earlier| earlier.get_password().unwrap().to_owned()).collect();
            let expected: Vec<&str> = match n {
                0 => vec!["gh-pass"],
                1 => vec!["gh-pass", "pw-1"],
                _ => vec!["pw-1", "pw-2"],
            };
            assert_eq!(versions, expected, "oldest first, the version before the push last, at most 2");
            assert!(entry.history.as_ref().unwrap().get_entries().iter().all(|earlier| earlier.history.is_none()));
        }
    }

    #[tokio::test]
    async fn push_writes_urls_and_totp_keys_as_keepassxc_keeps_them() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let jira = by_label(&pull_all(&db).await, "Jira").clone();
        let mut sent = jira.clone();
        sent.urls = vec!["https://jira.example.com".into(), "https://wiki.example.com".into(), "https://status.example.com".into()];
        sent.totp_uri = Some("otpauth://totp/Jira:bob?secret=GEZDGNBVGY3TQOJQ&issuer=Jira".into());
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Urls, ItemField::TotpUri])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { .. }));
        let opened = open_db(&db, DatabaseKey::new().with_password(PASSWORD_A));
        let entry = titled(&opened, "Jira");
        assert_eq!(entry.get(URL), Some("https://jira.example.com"));
        assert_eq!((entry.get("KP2A_URL_1"), entry.get("KP2A_URL_2")), (Some("https://wiki.example.com"), Some("https://status.example.com")));
        assert_eq!(entry.get(OTP), Some("otpauth://totp/Jira:bob?secret=GEZDGNBVGY3TQOJQ&issuer=Jira"));
        assert_eq!((entry.get(LEGACY_SEED), entry.get(LEGACY_SETTINGS)), (None, None), "the older fields give way to `otp`");

        // Fewer urls: the extra field left over goes.
        let jira = by_label(&pull_all(&db).await, "Jira").clone();
        let mut sent = jira.clone();
        sent.urls = vec!["https://jira.example.com".into(), "https://wiki.example.com".into()];
        sent.totp_uri = None;
        KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Urls, ItemField::TotpUri])).await.unwrap();
        let after = by_label(&pull_all(&db).await, "Jira").clone();
        assert_eq!(after.urls, vec!["https://jira.example.com".to_owned(), "https://wiki.example.com".to_owned()]);
        assert_eq!(after.totp_uri, None);
    }

    /// The url fields of an entry with `there` as its, once `urls` are written.
    fn urls_written(there: &[(&str, &str)], urls: &[&str]) -> BTreeMap<String, String> {
        let mut db = Database::with_config(quick_config());
        let mut root = db.root_mut();
        let id = login(&mut root, "One", "alice", "pw", "", there);
        let mut entry = root.entry_mut(id).unwrap();
        set_urls(&mut entry, &urls.iter().map(|url| (*url).to_owned()).collect::<Vec<_>>(), false, UrlsHad::default());
        entry.fields.keys().filter(|key| *key == URL || is_extra_url_key(key)).map(|key| (key.clone(), text(&entry, key))).collect()
    }

    fn fields(of: &[(&str, &str)]) -> BTreeMap<String, String> {
        of.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
    }

    /// #88445 N1: as Bitwarden's `merged_uris`, a url field is another's only
    /// where Pill was given its url and let it go.
    #[test]
    fn a_urls_patch_never_rewrites_or_drops_what_upstream_keeps() {
        // Kept as written, query and all, while Pill holds its normalized
        // form; a new one goes in after.
        let sso = (URL, "https://login.corp.example/sso?tenant=acme");
        assert_eq!(urls_written(&[sso], &["https://login.corp.example/sso", "https://new.example/"]), fields(&[sso, ("KP2A_URL_1", "https://new.example/")]));
        // One changed takes the field of the one it was.
        let (first, second) = ((URL, "https://a.example/"), ("URL_x", "https://b.example/?q"));
        assert_eq!(urls_written(&[first, second], &["https://b.example/", "https://c.example/"]), fields(&[(URL, "https://c.example/"), second]));
        // The first let go, the next one Pill holds is the entry's own; the
        // last let go, it has none.
        assert_eq!(urls_written(&[first, second], &["https://b.example/"]), fields(&[(URL, "https://b.example/?q")]));
        assert_eq!(urls_written(&[first, second], &[]), fields(&[(URL, "")]));
        // Never read as a web address, or longer than a pull carries: never in
        // Pill, so never let go there.
        let long = format!("https://long.example/{}", "x".repeat(URL_BYTES_MOST));
        let unheld = [("KP2A_URL", "androidapp://com.example"), ("KP2A_URL_1", "https://e.example/\u{1}"), ("KP2A_URL_2", long.as_str())];
        let there: Vec<_> = std::iter::once(first).chain(unheld).collect();
        assert_eq!(urls_written(&there, &[]), fields(&[&[(URL, "")], &unheld[..]].concat()));
        assert_eq!(urls_written(&there, &["https://d.example/"]), fields(&[&[(URL, "https://d.example/")], &unheld[..]].concat()));
        // Past the first `URLS_MOST` a pull carries, the over-long one no part
        // of the count: kept, whichever of those before it go.
        let many: Vec<(String, String)> = (1..=URLS_MOST + 1).map(|n| (format!("KP2A_URL_{n}"), format!("https://h{n}.example/"))).collect();
        let many: Vec<(&str, &str)> = [(URL, long.as_str())].into_iter().chain(many.iter().map(|(key, url)| (key.as_str(), url.as_str()))).collect();
        let held: Vec<&str> = many[1..=URLS_MOST].iter().map(|(_, url)| *url).collect();
        assert_eq!(urls_written(&many, &held), fields(&many), "all kept");
        assert_eq!(urls_written(&many, &held[1..]), fields(&[&many[..1], &many[2..]].concat()), "the first let go, the 33rd still there");
        assert_eq!(urls_written(&many, &[]), fields(&[many[0], many[URLS_MOST + 1]]));
        // Nothing upstream: Pill's, each once.
        assert_eq!(urls_written(&[], &["https://e.example/", "https://E.example/"]), fields(&[(URL, "https://e.example/")]));
    }

    /// The same through a pull as the hub is given it ([`bounded`]) and a push
    /// saved to the file.
    #[tokio::test]
    async fn a_pushed_edit_keeps_the_urls_its_pull_did_not_carry() {
        let scratch = Scratch::new();
        let path = fixture(&scratch);
        let mut db = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let id = id_of(&db, "Jira");
        let long = format!("https://long.example/{}", "x".repeat(URL_BYTES_MOST));
        {
            let mut jira = db.entry_mut(id).unwrap();
            put(&mut jira, "KP2A_URL_1", &long);
            for n in 2..=URLS_MOST + 2 {
                put(&mut jira, &format!("KP2A_URL_{n}"), &format!("https://h{n}.example/"));
            }
        }
        save_db(&db, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let pulled = bounded(PullBatch { items: pull_all(&path).await, ..Default::default() });
        let jira = by_label(&pulled.items, "Jira").clone();
        assert_eq!(jira.urls.len(), URLS_MOST, "the premise");
        let mut sent = jira.clone();
        sent.urls = urls_kept(&jira.urls).filter(|url| url != "https://h2.example/").collect();
        let outcome = KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Urls])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { .. }), "{outcome:?}");
        let after = titled(&open_db(&path, DatabaseKey::new().with_password(PASSWORD_A)), "Jira");
        assert_eq!(after.get("KP2A_URL_2"), None, "the one let go");
        assert_eq!((after.get(URL), after.get("KP2A_URL_1")), (Some("https://jira.example.com"), Some(long.as_str())));
        for n in 3..=URLS_MOST + 2 {
            assert_eq!(after.get(&format!("KP2A_URL_{n}")), Some(format!("https://h{n}.example/").as_str()));
        }
    }

    /// The entry `Jira`, its extra urls put in place of the fixture's.
    fn jira_with(scratch: &Scratch, more: &[(String, String)]) -> PathBuf {
        let path = fixture(scratch);
        let mut db = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let id = id_of(&db, "Jira");
        {
            let mut jira = db.entry_mut(id).unwrap();
            for key in extra_url_keys(&jira) {
                remove_field(&mut jira, &key);
            }
            for (key, url) in more {
                put(&mut jira, key, url);
            }
        }
        save_db(&db, &path, DatabaseKey::new().with_password(PASSWORD_A));
        path
    }

    /// `Jira` as the hub is given it, its urls as Pill keeps them.
    async fn jira_pulled(path: &Path) -> ExternalItem {
        let pulled = bounded(PullBatch { items: pull_all(path).await, ..Default::default() });
        by_label(&pulled.items, "Jira").clone().with(|item| item.urls = urls_kept(&item.urls).collect())
    }

    /// Pushes `jira` with `urls` in place of those it had, as the hub does: on
    /// its last revision, told what it had. What it is then.
    async fn urls_pushed(path: &Path, jira: &ExternalItem, urls: Vec<String>) -> ExternalItem {
        let sent = jira.clone().with(|item| item.urls = urls);
        let mut req = push_req(path, WritebackOp::Upsert, sent.clone(), Some(jira.external_hash.clone()), &[ItemField::Urls]);
        req.urls_given = Some(url_fingerprints(&req.secrets.salt, &jira.urls));
        match KeePassXcAdapter.push(&req).await.unwrap() {
            PushOutcome::Applied { new_hash, .. } => sent.with(|item| item.external_hash = new_hash),
            other => panic!("{other:?}"),
        }
    }

    fn jira_urls(path: &Path) -> Vec<String> {
        entry_urls(&titled(&open_db(path, DatabaseKey::new().with_password(PASSWORD_A)), "Jira"))
    }

    /// #89617: one url let go, then another before the next pull. Those a pull
    /// never carried move up among the first as they go, and stay.
    #[tokio::test]
    async fn urls_let_go_one_push_after_another_take_none_a_pull_did_not_carry() {
        let scratch = Scratch::new();
        let more: Vec<(String, String)> = (1..=URLS_MOST + 1).map(|n| (format!("KP2A_URL_{n}"), format!("https://h{n}.example/"))).collect();
        let path = jira_with(&scratch, &more);
        let before = jira_urls(&path);
        let mut jira = jira_pulled(&path).await;
        assert_eq!((before.len(), jira.urls.len()), (URLS_MOST + 2, URLS_MOST), "the premise");
        for gone in 1..=4 {
            let urls = jira.urls.iter().filter(|url| **url != format!("https://h{gone}.example/")).cloned().collect();
            jira = urls_pushed(&path, &jira, urls).await;
            let left: Vec<String> = before.iter().filter(|url| !(1..=gone).any(|n| **url == format!("https://h{n}.example/"))).cloned().collect();
            assert_eq!(jira_urls(&path), left, "{gone} let go, and nothing else");
        }
        // Pulled, they are Pill's, and its to let go.
        let jira = jira_pulled(&path).await;
        assert_eq!(jira.urls.len(), before.len() - 4);
        urls_pushed(&path, &jira, Vec::new()).await;
        assert_eq!(jira_urls(&path), Vec::<String>::new());
    }

    /// #89617: more urls added than let go, on an entry with more than a pull
    /// carries: the next pull carries every one Pill holds, and nothing the
    /// entry had is lost.
    #[tokio::test]
    async fn urls_added_to_an_oversized_entry_are_in_its_next_pull() {
        let scratch = Scratch::new();
        let app = |n: usize| format!("androidapp://com.example.a{n}");
        let more: Vec<(String, String)> = (1..=URLS_MOST + 3).map(|n| (format!("KP2A_URL_{n}"), if n <= 3 { app(n) } else { format!("https://h{n}.example/") })).collect();
        let path = jira_with(&scratch, &more);
        let before = jira_urls(&path);
        let jira = jira_pulled(&path).await;
        assert_eq!(jira.urls.len(), URLS_MOST - 3, "the premise: the app links are among those carried");
        let added = ["https://new1.example/", "https://new2.example/", "https://new3.example/"].map(str::to_owned);
        let urls: Vec<String> = jira.urls.iter().filter(|url| *url != "https://h5.example/").cloned().chain(added.clone()).collect();
        let jira = urls_pushed(&path, &jira, urls.clone()).await;
        let sorted = |mut urls: Vec<String>| {
            urls.sort();
            urls
        };
        let there = jira_urls(&path);
        assert_eq!(sorted(there.clone()), sorted(before.iter().filter(|url| *url != "https://h5.example/").cloned().chain(added).collect()), "nothing lost");
        assert_eq!(there[0], before[0], "its own url where it was");
        let pulled = jira_pulled(&path).await;
        assert_eq!(sorted(pulled.urls.clone()), sorted(urls.clone()), "every one Pill holds, and no other");
        assert_eq!(pulled.external_hash, jira.external_hash, "the revision the push told");
        // Let go before that pull, what was added goes, and it alone.
        let urls = urls.into_iter().filter(|url| url != "https://new3.example/").collect();
        urls_pushed(&path, &jira, urls).await;
        assert_eq!(sorted(jira_urls(&path)), sorted(there.into_iter().filter(|url| url != "https://new3.example/").collect()));
    }

    /// #90443, #90485: a url added that the entry has already, past what a pull
    /// carries, moves up among those: saved, though its urls are the same.
    #[tokio::test]
    async fn a_url_added_that_is_past_the_window_already_is_in_the_next_pull() {
        let web = |n: usize| format!("https://h{n}.example/");
        let extra = |count: usize, apps: usize| -> Vec<(String, String)> { (1..=count).map(|n| (format!("KP2A_URL_{n}"), if n <= apps { format!("androidapp://com.example.a{n}") } else { web(n) })).collect() };
        let sorted = |mut urls: Vec<String>| {
            urls.sort();
            urls
        };
        // App links among the first, which Pill does not hold.
        let scratch = Scratch::new();
        let path = jira_with(&scratch, &extra(URLS_MOST + 3, 3));
        let before = jira_urls(&path);
        let jira = jira_pulled(&path).await;
        let back = web(URLS_MOST + 3);
        assert!(!jira.urls.contains(&back) && before.contains(&back), "the premise");
        let urls = [&jira.urls[..], &[back]].concat();
        let pushed = urls_pushed(&path, &jira, urls.clone()).await;
        let pulled = jira_pulled(&path).await;
        assert_eq!((sorted(pulled.urls.clone()), &pulled.external_hash), (sorted(urls), &pushed.external_hash));
        assert_eq!(sorted(jira_urls(&path)), sorted(before), "nothing lost, nothing said twice");

        // Every one a website, and two let go with no pull since.
        let scratch = Scratch::new();
        let path = jira_with(&scratch, &extra(URLS_MOST + 2, 0));
        let jira = jira_pulled(&path).await;
        let jira = urls_pushed(&path, &jira, jira.urls.iter().filter(|url| **url != web(1) && **url != web(2)).cloned().collect()).await;
        let (before, back) = (jira_urls(&path), web(URLS_MOST + 2));
        assert_eq!(before.iter().position(|url| *url == back), Some(URLS_MOST), "the premise: still past them");
        let urls = [&jira.urls[..], &[back]].concat();
        urls_pushed(&path, &jira, urls.clone()).await;
        let pulled = jira_pulled(&path).await.urls.clone();
        assert!(urls.iter().all(|url| pulled.contains(url)), "{pulled:?}");
        assert_eq!(sorted(jira_urls(&path)), sorted(before));
    }

    /// #90485: a url added that the entry has past what a pull carries, written
    /// another way, is that one, moved up as it is written: none is made beside
    /// it. Let go before the next pull, it goes.
    #[tokio::test]
    async fn a_url_added_that_is_there_written_another_way_is_that_one() {
        let scratch = Scratch::new();
        let theirs = ["https://GitHub.com/login?tenant=acme", "example.com/auth"];
        let more: Vec<(String, String)> = (1..=URLS_MOST + 1)
            .map(|n| (format!("KP2A_URL_{n}"), if n <= 2 { format!("androidapp://com.example.a{n}") } else if n < URLS_MOST { format!("https://h{n}.example/") } else { theirs[n - URLS_MOST].to_owned() }))
            .collect();
        let path = jira_with(&scratch, &more);
        let before = jira_urls(&path);
        let jira = jira_pulled(&path).await;
        let added = theirs.map(|url| crate::normalize_url(url).unwrap());
        assert!(added.iter().zip(theirs).all(|(url, there)| url != there && !jira.urls.contains(url)), "the premise: {added:?}");
        let pushed = urls_pushed(&path, &jira, [&jira.urls[..], &added[..]].concat()).await;
        let sorted = |mut urls: Vec<String>| {
            urls.sort();
            urls
        };
        let there = jira_urls(&path);
        assert_eq!(sorted(there.clone()), sorted(before.clone()), "each as it was written, and none beside it");
        assert!(theirs.iter().all(|url| there[..URLS_MOST].iter().any(|carried| carried == url)), "{there:?}");
        assert_eq!(sorted(jira_pulled(&path).await.urls.clone()), sorted(pushed.urls.clone()));
        urls_pushed(&path, &pushed, jira.urls.clone()).await;
        assert_eq!(sorted(jira_urls(&path)), sorted(before.into_iter().filter(|url| !theirs.contains(&url.as_str())).collect()));
    }

    /// #90901: every url Pill had let go, and one kept that the entry has past
    /// what a pull carries, in whatever way it is written: that one is the
    /// entry's own, never left blank. One Pill does not hold never is.
    #[tokio::test]
    async fn an_entry_left_only_a_url_past_the_window_has_it_as_its_own() {
        for theirs in ["https://last.example/", "https://Last.example"] {
            let scratch = Scratch::new();
            let mut more: Vec<(String, String)> = (1..=URLS_MOST).map(|n| (format!("KP2A_URL_{n}"), format!("https://h{n}.example/"))).collect();
            more.push((format!("KP2A_URL_{}", URLS_MOST + 1), theirs.to_owned()));
            let path = jira_with(&scratch, &more);
            let jira = jira_pulled(&path).await;
            let kept = "https://last.example/".to_owned();
            assert!(jira.urls.len() == URLS_MOST && !jira.urls.contains(&kept), "the premise");
            urls_pushed(&path, &jira, vec![kept.clone()]).await;
            // The other past the window is no url Pill had: it stays where it was.
            let after = titled(&open_db(&path, DatabaseKey::new().with_password(PASSWORD_A)), "Jira");
            assert_eq!(after.get(URL), Some(theirs));
            assert_eq!(jira_urls(&path), [theirs.to_owned(), format!("https://h{URLS_MOST}.example/")], "said once, and nothing else lost");
            assert!(jira_pulled(&path).await.urls.contains(&kept));
        }
    }

    /// #90485: the entry's own url, which Pill cannot read, keeps its place, and
    /// a url said twice among the first gives way instead.
    #[test]
    fn an_added_url_moves_up_to_where_one_is_said_again() {
        let mut db = Database::with_config(quick_config());
        let mut root = db.root_mut();
        let id = login(&mut root, "One", "alice", "pw", "cmd://ssh host", &[]);
        let mut entry = root.entry_mut(id).unwrap();
        let had: Vec<String> = (1..=URLS_MOST - 2).map(|n| format!("https://h{n}.example/")).collect();
        for (n, url) in had.iter().map(String::as_str).chain(["https://H1.example/"]).enumerate() {
            put(&mut entry, &format!("KP2A_URL_{}", n + 1), url);
        }
        assert_eq!(entry_urls(&entry).len(), URLS_MOST, "the premise: as many as a pull carries");
        let urls = [&had[..], &["https://new.example/".to_owned()]].concat();
        set_urls(&mut entry, &urls, false, UrlsHad { salt: SALT, given: Some(&url_fingerprints(SALT, &had)) });
        assert_eq!((entry.get(URL), entry.get("KP2A_URL_31"), entry.get("KP2A_URL_32")), (Some("cmd://ssh host"), Some("https://new.example/"), Some("https://H1.example/")));
        let there = entry_urls(&entry);
        let carried: BTreeSet<String> = urls_kept(&there).collect();
        assert_eq!(carried, urls.into_iter().collect(), "the next pull carries every one");
    }

    /// The entry's own url is never moved, though it is one Pill cannot read
    /// and every other a pull carries is Pill's: the one added stays past them,
    /// and is Pill's to let go of all the same. A value moved is kept protected.
    #[test]
    fn an_added_url_moves_up_past_no_entrys_own() {
        let mut db = Database::with_config(quick_config());
        let mut root = db.root_mut();
        let id = login(&mut root, "One", "alice", "pw", "cmd://ssh host", &[]);
        let mut entry = root.entry_mut(id).unwrap();
        let urls: Vec<String> = (1..=URLS_MOST).map(|n| format!("https://h{n}.example/")).collect();
        for (n, url) in urls.iter().enumerate().take(URLS_MOST - 1) {
            put(&mut entry, &format!("KP2A_URL_{}", n + 1), url);
        }
        set_urls(&mut entry, &urls, false, UrlsHad { salt: SALT, given: Some(&url_fingerprints(SALT, &urls[..URLS_MOST - 1])) });
        assert_eq!((entry.get(URL), entry.get("KP2A_URL_32")), (Some("cmd://ssh host"), Some("https://h32.example/")));
        set_urls(&mut entry, &urls[..URLS_MOST - 1], false, UrlsHad { salt: SALT, given: Some(&url_fingerprints(SALT, &urls)) });
        assert_eq!((entry.get(URL), entry.get("KP2A_URL_32")), (Some("cmd://ssh host"), None));

        entry.fields.insert("KP2A_URL_2".into(), Value::protected("androidapp://com.example"));
        set_urls(&mut entry, &[&urls[..1], &urls[2..]].concat(), false, UrlsHad { salt: SALT, given: Some(&url_fingerprints(SALT, &urls)) });
        assert_eq!((entry.get("KP2A_URL_2"), entry.get("KP2A_URL_32")), (Some("https://h32.example/"), Some("androidapp://com.example")));
        assert!(matches!(entry.fields.get("KP2A_URL_32"), Some(Value::Protected(_))), "as it was");
    }

    #[tokio::test]
    async fn push_creates_an_entry_in_its_vault() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let new = ExternalItem::new("", "Linear").with(|item| {
            item.vault = Some("Work/Tools".into());
            item.username = "erin".into();
            item.password = "linear-pass".into();
            item.urls = vec!["https://linear.app".into()];
            item.totp_uri = Some("otpauth://totp/Linear:erin?secret=JBSWY3DPEHPK3PXP".into());
            item.notes = Some("made in Pill".into());
        });
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, new, None, &ItemField::ALL)).await.unwrap();
        let PushOutcome::Applied { external_id, new_hash, .. } = outcome else { panic!("not applied") };
        assert_eq!(external_id.len(), 36);
        let items = pull_all(&db).await;
        let linear = by_label(&items, "Linear");
        assert_eq!(linear.external_id, external_id);
        assert_eq!(linear.external_hash, new_hash);
        assert_eq!(linear.vault.as_deref(), Some("Work/Tools"), "a missing group is made");
        assert_eq!((linear.username.as_str(), linear.password.as_str(), linear.notes.as_deref()), ("erin", "linear-pass", Some("made in Pill")));
        assert_eq!(linear.urls, vec!["https://linear.app".to_owned()]);
        assert_eq!(linear.totp_uri.as_deref(), Some("otpauth://totp/Linear:erin?secret=JBSWY3DPEHPK3PXP"));
        assert_eq!(items.len(), 6);
        // At the root, by the root's name.
        let root = ExternalItem::new("", "Root one").with(|item| {
            item.vault = Some("Passwords".into());
            item.password = "pw".into();
        });
        KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, root, None, &[])).await.unwrap();
        assert_eq!(by_label(&pull_all(&db).await, "Root one").vault.as_deref(), Some("Passwords"));
    }

    #[tokio::test]
    async fn push_answers_a_conflict_when_the_file_changed_and_writes_nothing() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let github = by_label(&pull_all(&db).await, "GitHub").clone();

        // KeePassXC changes the entry meanwhile.
        let mut edited = open_db(&db, DatabaseKey::new().with_password(PASSWORD_A));
        let id = id_of(&edited, "GitHub");
        put(&mut edited.entry_mut(id).unwrap(), PASSWORD, "changed-in-keepassxc");
        save_db(&edited, &db, DatabaseKey::new().with_password(PASSWORD_A));
        let on_disk = fs::read(&db).unwrap();

        let mut sent = github.clone();
        sent.password = "from-pill".into();
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        let PushOutcome::Conflict { upstream } = outcome else { panic!("no conflict") };
        assert_eq!(upstream.password, "changed-in-keepassxc");
        assert_eq!(upstream.external_hash, item_hash(SALT, &upstream));
        assert_eq!(fs::read(&db).unwrap(), on_disk, "never written over");
        assert_eq!(scratch.names(), BTreeSet::from(["vault.kdbx".to_owned()]), "no backup, temp file or lock left");

        // An unknown id is not there.
        let ghost = ExternalItem::new("00000000-0000-4000-8000-000000000000", "Ghost");
        assert_eq!(KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, ghost, None, &[ItemField::Password])).await, Err(SyncError::NotFound));
        // The same values again write nothing.
        let same = by_label(&pull_all(&db).await, "GitHub").clone();
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, same.clone(), Some(same.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: same.external_id.clone(), new_hash: same.external_hash.clone(), updated_at: same.external_updated_at });
        assert_eq!(fs::read(&db).unwrap(), on_disk);
        // Absent notes written empty read the same: still nothing written.
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, same.clone(), Some(same.external_hash.clone()), &[ItemField::Notes, ItemField::Urls, ItemField::Label])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Applied { ref new_hash, .. } if *new_hash == same.external_hash));
        assert_eq!(fs::read(&db).unwrap(), on_disk, "no save and no history for a change Pill cannot see");
    }

    #[tokio::test]
    async fn push_deletes_into_the_recycle_bin_unless_it_changed() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let items = pull_all(&db).await;
        let aws = by_label(&items, "AWS").clone();
        let jira = by_label(&items, "Jira").clone();

        // A stale revision: a conflict, nothing deleted.
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Delete, aws.clone(), Some(jira.external_hash.clone()), &[])).await.unwrap();
        assert!(matches!(outcome, PushOutcome::Conflict { ref upstream } if upstream.label == "AWS"));
        assert_eq!(pull_all(&db).await.len(), 5);

        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Delete, aws.clone(), Some(aws.external_hash.clone()), &[])).await.unwrap();
        assert_eq!(outcome, PushOutcome::Applied { external_id: aws.external_id.clone(), new_hash: String::new(), updated_at: None });
        let labels: BTreeSet<String> = pull_all(&db).await.iter().map(|item| item.label.clone()).collect();
        assert!(!labels.contains("AWS"));
        let opened = open_db(&db, DatabaseKey::new().with_password(PASSWORD_A));
        assert!(titles_in(&opened, RECYCLE_BIN_NAME).contains(&"AWS".to_owned()), "moved to the recycle bin");
        // Once in the bin, it is gone.
        assert_eq!(KeePassXcAdapter.push(&push_req(&db, WritebackOp::Delete, aws, None, &[])).await, Err(SyncError::NotFound));

        // With the recycle bin off, removed for good.
        let mut off = open_db(&db, DatabaseKey::new().with_password(PASSWORD_A));
        off.meta.recyclebin_enabled = Some(false);
        save_db(&off, &db, DatabaseKey::new().with_password(PASSWORD_A));
        KeePassXcAdapter.push(&push_req(&db, WritebackOp::Delete, jira.clone(), Some(jira.external_hash.clone()), &[])).await.unwrap();
        let opened = open_db(&db, DatabaseKey::new().with_password(PASSWORD_A));
        assert!(!opened.iter_all_entries().any(|entry| entry.get(TITLE) == Some("Jira")));
        assert_eq!(opened.deleted_objects.len(), 1);
    }

    #[tokio::test]
    async fn a_recycle_bin_known_by_name_alone_is_named_or_one_is_made() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        fixture.meta.recyclebin_uuid = None;
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let aws = by_label(&pull_all(&path).await, "AWS").clone();
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Delete, aws.clone(), Some(aws.external_hash.clone()), &[])).await.unwrap();
        let opened = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let bin = child_group(&opened, opened.root().id(), |group| group.name == RECYCLE_BIN_NAME).unwrap();
        assert_eq!(opened.meta.recyclebin_uuid, Some(bin.uuid()), "named in the database, as KeePassXC needs");
        assert!(opened.meta.recyclebin_changed.is_some());
        assert!(titles_in(&opened, RECYCLE_BIN_NAME).contains(&"AWS".to_owned()));

        // No bin at all: one is made and named.
        let mut fixture = fixture_db();
        fixture.meta.recyclebin_uuid = None;
        let bin = child_group(&fixture, fixture.root().id(), |group| group.name == RECYCLE_BIN_NAME).unwrap();
        fixture.group_mut(bin).unwrap().remove();
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let jira = by_label(&pull_all(&path).await, "Jira").clone();
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Delete, jira.clone(), Some(jira.external_hash.clone()), &[])).await.unwrap();
        let opened = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let bin = child_group(&opened, opened.root().id(), |group| group.name == RECYCLE_BIN_NAME).expect("made");
        assert_eq!(opened.meta.recyclebin_uuid, Some(bin.uuid()));
        assert_eq!(titles_in(&opened, RECYCLE_BIN_NAME), ["Jira"]);
        assert!(!pull_all(&path).await.iter().any(|item| item.label == "Jira"));
    }

    #[tokio::test]
    async fn push_refuses_a_wrong_password_a_missing_file_and_a_held_lock() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let github = by_label(&pull_all(&db).await, "GitHub").clone();
        let on_disk = fs::read(&db).unwrap();

        let mut wrong = push_req(&db, WritebackOp::Upsert, github.clone(), None, &[ItemField::Password]);
        wrong.secrets = secrets(Some("wrong"));
        assert_eq!(KeePassXcAdapter.push(&wrong).await, Err(SyncError::BadCredential));
        let gone = push_req(&scratch.file("gone.kdbx"), WritebackOp::Upsert, github.clone(), None, &[ItemField::Password]);
        assert_eq!(KeePassXcAdapter.push(&gone).await, Err(SyncError::Unavailable("kdbx_not_found".into())));

        // Another push holds the lock: refused once it has waited.
        fs::write(sibling(&db, ".pill.lock"), b"1").unwrap();
        let held = push_req(&db, WritebackOp::Upsert, github.clone(), None, &[ItemField::Password]);
        assert_eq!(KeePassXcAdapter.push(&held).await, Err(SyncError::Provider("kdbx_busy".into())));
        assert!(sibling(&db, ".pill.lock").exists(), "another's lock is not taken");
        fs::remove_file(sibling(&db, ".pill.lock")).unwrap();
        assert_eq!(fs::read(&db).unwrap(), on_disk);
        assert_eq!(scratch.names(), BTreeSet::from(["vault.kdbx".to_owned()]));
    }

    #[tokio::test]
    async fn concurrent_pushes_each_apply_under_the_lock() {
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let items = pull_all(&db).await;
        let mut pushes = Vec::new();
        for label in ["GitHub", "Jira", "AWS", "Steam"] {
            let mut sent = by_label(&items, label).clone();
            sent.notes = Some(format!("{label} note"));
            let req = push_req(&db, WritebackOp::Upsert, sent, None, &[ItemField::Notes]);
            pushes.push(tokio::spawn(async move { KeePassXcAdapter.push(&req).await }));
        }
        for push in pushes {
            assert!(matches!(push.await.unwrap(), Ok(PushOutcome::Applied { .. })));
        }
        let items = pull_all(&db).await;
        for label in ["GitHub", "Jira", "AWS", "Steam"] {
            assert_eq!(by_label(&items, label).notes.as_deref(), Some(format!("{label} note").as_str()), "no push lost");
        }
        assert!(!sibling(&db, ".pill.lock").exists());
    }

    #[tokio::test]
    async fn a_kdbx3_database_is_read_but_never_written() {
        // keepass-rs's own KDBX 3.1 fixture (`tests/resources/test_db_with_password.kdbx`, MIT).
        let scratch = Scratch::new();
        let db = scratch.file("v3.kdbx");
        fs::write(&db, base64::engine::general_purpose::STANDARD.decode(KDBX3_FIXTURE.split_whitespace().collect::<String>()).unwrap()).unwrap();
        assert!(matches!(DatabaseVersion::parse(&fs::read(&db).unwrap()).unwrap(), DatabaseVersion::KDB3(_)));
        let batch = KeePassXcAdapter.pull(&pull_req(&db, Some("demopass"))).await.unwrap();
        assert!(batch.complete && !batch.items.is_empty());
        assert_eq!(batch.supports_writeback, Some(false), "told on the pull, before any change is taken here");
        assert_eq!(KeePassXcAdapter.pull(&pull_req(&db, Some("wrong"))).await, Err(SyncError::BadCredential));
        let on_disk = fs::read(&db).unwrap();
        let item = batch.items[0].clone();
        let mut req = push_req(&db, WritebackOp::Upsert, item.clone().with(|item| item.password = "changed".into()), Some(item.external_hash.clone()), &[ItemField::Password]);
        req.secrets = secrets(Some("demopass"));
        assert_eq!(KeePassXcAdapter.push(&req).await, Err(SyncError::ReadOnly));
        assert_eq!(fs::read(&db).unwrap(), on_disk, "never converted to KDBX 4");
        assert_eq!(scratch.names(), BTreeSet::from(["v3.kdbx".to_owned()]));
    }

    #[test]
    fn credentials_read_as_a_password_or_json() {
        let none = BTreeMap::new();
        let plain = key_material(&secrets(Some("{not json")), &none).unwrap();
        assert_eq!(plain.password.as_deref().map(String::as_str), Some("{not json"));
        let json = key_material(&secrets(Some(r#"{"password":"pw","keyfile_base64":"AQID"}"#)), &none).unwrap();
        assert_eq!((json.password.as_deref().map(String::as_str), json.keyfile.as_deref().map(Vec::as_slice)), (Some("pw"), Some(&[1u8, 2, 3][..])));
        assert!(matches!(key_material(&secrets(Some(r#"{"keyfile_base64":"%%%"}"#)), &none), Err(SyncError::BadCredential)));
        assert!(matches!(key_material(&secrets(Some("")), &none), Err(SyncError::BadCredential)));
        // A master password that happens to be a JSON object with no key Pill reads.
        for password in ["{}", r#"{"pin": 1}"#] {
            let kept = key_material(&secrets(Some(password)), &none).unwrap();
            assert_eq!(kept.password.as_deref().map(String::as_str), Some(password));
        }
    }

    #[tokio::test]
    async fn a_database_with_an_attachment_is_read_but_never_written() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        assert!(writable(&fixture));
        let id = id_of(&fixture, "Jira");
        fixture.entry_mut(id).unwrap().add_attachment("id.pdf", Value::protected(b"id.pdf bytes".to_vec()));
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let on_disk = fs::read(&path).unwrap();
        let batch = KeePassXcAdapter.pull(&pull_req(&path, Some(PASSWORD_A))).await.unwrap();
        assert_eq!(batch.supports_writeback, Some(false), "told on the pull, before any change is taken here");
        let github = by_label(&batch.items, "GitHub").clone();
        // A stale revision too: refused as read-only, never a conflict to settle.
        let sent = github.clone().with(|item| item.password = "from-pill".into());
        assert_eq!(KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some("h1:stale".into()), &[ItemField::Password])).await, Err(SyncError::ReadOnly));
        assert_eq!(fs::read(&path).unwrap(), on_disk);
        assert_eq!(scratch.names(), BTreeSet::from(["vault.kdbx".to_owned()]));
    }

    /// Auto-type as KeePassXC keeps it for a window that takes the entry's
    /// own sequence: `<KeystrokeSequence/>`, there and empty.
    fn window_alone(window: &str) -> AutoType {
        AutoType { enabled: true, associations: vec![AutoTypeAssociation { window: window.into(), sequence: String::new() }], ..Default::default() }
    }

    /// VS-4R1 #1: KeePassXC refuses the whole database where an auto-type
    /// association lacks its (empty) sequence or window, so a save of any
    /// entry keeps every one's: another's, its own, one in a history.
    #[tokio::test]
    async fn a_save_keeps_every_auto_type_association_whole() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        for (title, auto_type) in [("GitHub", window_alone("*GitHub*")), ("AWS", window_alone(""))] {
            let id = id_of(&fixture, title);
            fixture.entry_mut(id).unwrap().autotype = Some(auto_type);
        }
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let associations = |expected: usize| {
            let xml = inner_xml(&path);
            let whole = |tag: &str| xml.matches(&format!("<{tag}/>")).count() + xml.matches(&format!("</{tag}>")).count();
            assert_eq!(xml.matches("<Association>").count(), expected);
            assert_eq!((whole("Window"), whole("KeystrokeSequence")), (expected, expected), "each with both");
        };
        associations(2);

        // A sibling edited, then one deleted.
        let items = pull_all(&path).await;
        let jira = by_label(&items, "Jira").clone();
        let sent = jira.clone().with(|item| item.password = "new-jira-pass".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        associations(2);
        let steam = by_label(&items, "Steam").clone();
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Delete, steam.clone(), Some(steam.external_hash.clone()), &[])).await.unwrap();
        associations(2);
        // The entry itself: its earlier version keeps its own beside it.
        let github = by_label(&items, "GitHub").clone();
        let sent = github.clone().with(|item| item.password = "new-gh-pass".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        associations(3);
        let opened = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        assert_eq!(titled(&opened, "GitHub").autotype, Some(window_alone("*GitHub*")));
        assert_eq!(titled(&opened, "AWS").autotype, Some(window_alone("")));
    }

    /// VS-4R1 #2: KeePassXC's "unlimited" history is `-1`: such a database
    /// opens, stays unlimited once saved, and loses no version.
    #[tokio::test]
    async fn an_unlimited_history_stays_unlimited_and_whole() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        fixture.meta.history_max_items = Some(-1);
        fixture.meta.history_max_size = Some(-1);
        let id = id_of(&fixture, "GitHub");
        let mut github = fixture.entry_mut(id).unwrap();
        let mut history = History::default();
        for n in (0..30).rev() {
            let mut earlier = Entry::clone(&github);
            put(&mut earlier, PASSWORD, &format!("gh-old-{n}"));
            history.add_entry(earlier);
        }
        github.history = Some(history);
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        let unlimited = || {
            let xml = inner_xml(&path);
            assert!(xml.contains("<HistoryMaxItems>-1</HistoryMaxItems>") && xml.contains("<HistoryMaxSize>-1</HistoryMaxSize>"), "{}", &xml[..xml.len().min(2000)]);
        };
        unlimited();

        let github = by_label(&pull_all(&path).await, "GitHub").clone();
        let sent = github.clone().with(|item| item.password = "gh-new".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        unlimited();
        let entry = titled(&open_db(&path, DatabaseKey::new().with_password(PASSWORD_A)), "GitHub");
        let versions: Vec<String> = entry.history.as_ref().unwrap().get_entries().iter().map(|earlier| text(earlier, PASSWORD)).collect();
        let expected: Vec<String> = (0..30).map(|n| format!("gh-old-{n}")).chain(["gh-pass".to_owned()]).collect();
        assert_eq!(versions, expected, "every version kept, oldest first");
    }

    /// A save changes nothing of what it was not asked to: text around
    /// blanks, an empty field of the owner's own, a group's tags, icons, a
    /// moved entry's former group, the KDF and what plugins keep.
    #[tokio::test]
    async fn a_save_keeps_what_pill_does_not_read() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let mut fixture = fixture_db();
        let KdfConfig::Argon2 { version, .. } = DatabaseConfig::default().kdf_config else { panic!("the default's KDF") };
        fixture.config.kdf_config = KdfConfig::Argon2id { iterations: 1, memory: 64 * 1024, parallelism: 1, version };
        let id = id_of(&fixture, "AWS");
        let mut aws = fixture.entry_mut(id).unwrap();
        for (key, value) in [(USERNAME, "  root "), (NOTES, "\n line one\n\tline <two> & \"three\"\n\n"), ("Empty", "")] {
            put(&mut aws, key, value);
        }
        put(&mut aws, PASSWORD, " spaced pass ");
        aws.quality_check = false;
        aws.override_url = Some("cmd://ssh".into());
        aws.set_icon_custom_new(vec![1, 2, 3]).name = Some("aws.png".into());
        let work = child_group(&fixture, fixture.root().id(), |group| group.name == "Work").unwrap();
        fixture.group_mut(work).unwrap().tags = vec!["team".into(), "eu".into()];
        let steam = id_of(&fixture, "Steam");
        fixture.entry_mut(steam).unwrap().move_to(work).unwrap();
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));

        let before = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let items = pull_all(&path).await;
        let aws = by_label(&items, "AWS");
        assert_eq!((aws.username.as_str(), aws.password.as_str()), ("  root ", " spaced pass "));
        assert_eq!(aws.notes.as_deref(), Some("\n line one\n\tline <two> & \"three\"\n\n"));
        let github = by_label(&items, "GitHub").clone();
        let sent = github.clone().with(|item| item.password = "new-gh-pass".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Password])).await.unwrap();

        // Put back by hand, the entry pushed is the one difference.
        let mut after = open_db(&path, DatabaseKey::new().with_password(PASSWORD_A));
        let pushed = titled(&after, "GitHub");
        assert_eq!(pushed.get(PASSWORD), Some("new-gh-pass"));
        let id = pushed.id();
        *after.entry_mut(id).unwrap() = titled(&before, "GitHub");
        assert_eq!(after, before);
        assert_eq!((titled(&after, "AWS").get("Empty"), after.num_custom_icons()), (Some(""), 1));
    }

    /// VS-4R1, on a file KeePassXC 2.7.6 itself saved (KDBX 4.0, its history
    /// unlimited, an auto-type association with an empty sequence): read,
    /// written back, and saved as the 4.1 KeePassXC reads too.
    #[tokio::test]
    async fn a_file_keepassxc_saved_is_written_back_whole() {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        fs::write(&path, base64::engine::general_purpose::STANDARD.decode(KEEPASSXC_FIXTURE.split_whitespace().collect::<String>()).unwrap()).unwrap();
        let version = || DatabaseVersion::parse(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(version(), DatabaseVersion::KDB4(0));
        let items = pull_all(&path).await;
        let jira = by_label(&items, "Jira").clone();
        assert_eq!(jira.username, "bob-2", "KeePassXC's own edit");
        let sent = jira.clone().with(|item| item.password = "from-pill".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        assert_eq!(version(), DatabaseVersion::KDB4(1));
        let xml = inner_xml(&path);
        for kept in ["<HistoryMaxItems>-1</HistoryMaxItems>", "<HistoryMaxSize>-1</HistoryMaxSize>", "<Window>*GitHub*</Window>", "<KeystrokeSequence/>"] {
            assert!(xml.contains(kept), "{kept}");
        }
        let after = titled(&open_db(&path, DatabaseKey::new().with_password(PASSWORD_A)), "Jira");
        let versions: Vec<String> = after.history.as_ref().unwrap().get_entries().iter().map(|earlier| text(earlier, USERNAME)).collect();
        assert_eq!(versions, ["bob", "bob-2"], "KeePassXC's earlier version, then the one before the push");
        assert_eq!(pull_all(&path).await.len(), items.len());
    }

    /// GitHub's one earlier version under the id `of` says, Jira's under its
    /// own.
    fn with_a_version_under(of: impl FnOnce(&mut Database) -> Entry) -> Database {
        let mut db = fixture_db();
        let mut misfiled = of(&mut db);
        put(&mut misfiled, PASSWORD, "gh-older");
        let mut jira = titled(&db, "Jira");
        put(&mut jira, PASSWORD, "jira-older");
        for (title, earlier) in [("GitHub", misfiled), ("Jira", jira)] {
            let id = id_of(&db, title);
            let mut history = History::default();
            history.add_entry(earlier);
            db.entry_mut(id).unwrap().history = Some(history);
        }
        db
    }

    /// Reads whole, each version where it was, and is never written.
    async fn reads_whole_and_is_never_written(db: &Database) {
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let key = || DatabaseKey::new().with_password(PASSWORD_A);
        save_db(db, &path, key());
        let opened = open_db(&path, key());
        for (title, now, earlier) in [("GitHub", "gh-pass", "gh-older"), ("Jira", "jira-pass", "jira-older")] {
            let entry = titled(&opened, title);
            let versions: Vec<String> = entry.history.as_ref().unwrap().get_entries().iter().map(|version| text(version, PASSWORD)).collect();
            assert_eq!((text(&entry, PASSWORD).as_str(), versions), (now, vec![earlier.to_owned()]), "{title}");
            let ids = |entry: &Entry| entry.history.as_ref().unwrap().get_entries().iter().map(Entry::id).collect::<Vec<_>>();
            assert_eq!(ids(&entry), ids(&titled(db, title)), "{title}: under the id it had");
        }
        let batch = KeePassXcAdapter.pull(&pull_req(&path, Some(PASSWORD_A))).await.unwrap();
        assert_eq!((batch.items.len(), batch.complete, batch.supports_writeback), (5, true, Some(false)));
        let on_disk = fs::read(&path).unwrap();
        let aws = by_label(&batch.items, "AWS").clone();
        let sent = aws.clone().with(|item| item.password = "from-pill".into());
        assert_eq!(KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(aws.external_hash.clone()), &[ItemField::Password])).await, Err(SyncError::ReadOnly));
        assert_eq!(fs::read(&path).unwrap(), on_disk);
    }

    /// VS-4R1 P2-2: an earlier version under another entry's id was read over
    /// that entry's history (vendor/keepass/PILL.md).
    #[tokio::test]
    async fn history_versions_under_another_entrys_id_stay_where_they_are() {
        reads_whole_and_is_never_written(&with_a_version_under(|db| titled(db, "Jira"))).await;
    }

    /// VS-4R1 P2-2: one under an id no entry has failed every pull.
    #[tokio::test]
    async fn history_versions_under_no_entrys_id_are_read() {
        let none = |db: &mut Database| {
            let id = login(&mut db.root_mut(), "Gone", "", "", "", &[]);
            let gone = titled(db, "Gone");
            db.entry_mut(id).unwrap().remove();
            gone
        };
        reads_whole_and_is_never_written(&with_a_version_under(none)).await;
    }

    /// VS-4R1 P2-3: a character XML cannot hold would have KeePassXC open
    /// none of the database, and the next save put it in the backup too.
    #[tokio::test]
    async fn what_xml_cannot_hold_is_never_written() {
        const BAD: [char; 7] = ['\0', '\u{8}', '\u{B}', '\u{C}', '\u{1B}', '\u{FFFE}', '\u{FFFF}'];
        let scratch = Scratch::new();
        let db = fixture(&scratch);
        let bad: String = BAD.iter().collect();
        let github = by_label(&pull_all(&db).await, "GitHub").clone();
        let sent = github.clone().with(|item| {
            item.label = format!("Git{bad}Hub");
            item.username = format!("{bad}alice");
            item.password = format!("pw{bad}!");
            item.notes = Some(format!("one{bad}\ttwo\nthree é 🔑"));
        });
        let outcome = KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, sent, Some(github.external_hash.clone()), &[ItemField::Label, ItemField::Username, ItemField::Password, ItemField::Notes])).await.unwrap();
        let PushOutcome::Applied { new_hash, .. } = outcome else { panic!("{outcome:?}") };
        let new = ExternalItem::new("", "New").with(|item| {
            item.vault = Some(format!("Work/To{bad}ols"));
            item.password = "new-pass".into();
        });
        KeePassXcAdapter.push(&push_req(&db, WritebackOp::Upsert, new, None, &ItemField::ALL)).await.unwrap();
        let xml = inner_xml(&db);
        assert!(!xml.contains(BAD), "none in the file");
        let items = pull_all(&db).await;
        let after = by_label(&items, "GitHub");
        assert_eq!((after.username.as_str(), after.notes.as_deref()), ("alice", Some("one\ttwo\nthree é 🔑")));
        assert_eq!(after.password, format!("pw{bad}!"), "a protected value is base64 there: whole");
        assert_eq!(after.external_hash, new_hash, "told as a pull reads it");
        assert_eq!(by_label(&items, "New").vault.as_deref(), Some("Work/Tools"));
    }

    /// The live check (VS-4R1): KeePassXC's own CLI, named by
    /// `PILL_TEST_KEEPASSXC_CLI`, saves a database with an unlimited history
    /// and an auto-type association with no sequence of its own; Pill edits
    /// and deletes in it; KeePassXC opens what Pill saved and finds each
    /// change, and all the rest. Never run unless asked for by that name.
    #[tokio::test]
    async fn keepassxc_itself_opens_what_a_push_saved() {
        let Some(cli) = std::env::var_os("PILL_TEST_KEEPASSXC_CLI") else { return };
        let scratch = Scratch::new();
        let path = scratch.file("vault.kdbx");
        let keepassxc = |args: &[&str]| {
            let mut run = std::process::Command::new(&cli);
            run.args(args).env("QT_QPA_PLATFORM", "offscreen").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            let mut child = run.spawn().unwrap();
            writeln!(child.stdin.take().unwrap(), "{PASSWORD_A}").unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        };
        let file = path.display().to_string();
        let mut fixture = fixture_db();
        fixture.meta.history_max_items = Some(-1);
        fixture.meta.history_max_size = Some(-1);
        let id = id_of(&fixture, "GitHub");
        fixture.entry_mut(id).unwrap().autotype = Some(window_alone("*GitHub*"));
        save_db(&fixture, &path, DatabaseKey::new().with_password(PASSWORD_A));
        // Saved by KeePassXC, as its own file.
        keepassxc(&["edit", "-q", "-u", "bob-2", &file, "/Work/Jira"]);

        let items = pull_all(&path).await;
        let jira = by_label(&items, "Jira").clone();
        assert_eq!(jira.username, "bob-2");
        let sent = jira.clone().with(|item| item.password = "from-pill".into());
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, sent, Some(jira.external_hash.clone()), &[ItemField::Password])).await.unwrap();
        let aws = by_label(&items, "AWS").clone();
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Delete, aws.clone(), Some(aws.external_hash.clone()), &[])).await.unwrap();
        let new = ExternalItem::new("", "Linear").with(|item| {
            item.vault = Some("Work/Tools".into());
            item.password = "linear-pass".into();
            item.notes = Some("one\u{C}two\u{B}\u{1B}\u{FFFE}three".into());
        });
        KeePassXcAdapter.push(&push_req(&path, WritebackOp::Upsert, new, None, &ItemField::ALL)).await.unwrap();

        assert_eq!(keepassxc(&["show", "-q", "-s", "-a", "Notes", &file, "/Work/Tools/Linear"]).trim(), "onetwothree");
        assert_eq!(keepassxc(&["show", "-q", "-s", "-a", "Password", &file, "/Work/Jira"]).trim(), "from-pill");
        assert_eq!(keepassxc(&["show", "-q", "-s", "-a", "Password", &file, "/Work/Tools/Linear"]).trim(), "linear-pass");
        assert_eq!(keepassxc(&["show", "-q", "-s", "-a", "Password", &file, "/GitHub"]).trim(), "gh-pass");
        assert!(keepassxc(&["ls", "-q", &file, "/Recycle Bin"]).contains("AWS"));
        let xml = keepassxc(&["export", "-q", "-f", "xml", &file]);
        for kept in ["<HistoryMaxItems>-1</HistoryMaxItems>", "<HistoryMaxSize>-1</HistoryMaxSize>", "<Window>*GitHub*</Window>", "<KeystrokeSequence/>"] {
            assert!(xml.contains(kept), "{kept}");
        }
        // And KeePassXC saves it again, for Pill to read.
        keepassxc(&["edit", "-q", "-u", "bob-3", &file, "/Work/Jira"]);
        assert_eq!(by_label(&pull_all(&path).await, "Jira").username, "bob-3");
    }

    #[test]
    fn a_prepared_file_never_committed_is_removed() {
        let scratch = Scratch::new();
        let target = scratch.file("vault.kdbx");
        drop(Prepared::write(&target, b"new").unwrap());
        assert!(scratch.names().is_empty(), "no temp file left");
        Prepared::write(&target, b"new").unwrap().commit(&target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(scratch.names(), BTreeSet::from(["vault.kdbx".to_owned()]));
    }

    #[test]
    fn otpauth_parts_are_percent_encoded() {
        assert_eq!(totp_uri_of("My Bank", "a@b.c", "abcd efgh", 30, 6, None, false), "otpauth://totp/My%20Bank:a%40b.c?secret=ABCDEFGH&period=30&digits=6&issuer=My%20Bank");
        assert_eq!(totp_uri_of("", "", "AB==", 30, 6, None, false), "otpauth://totp/KeePassXC:none?secret=AB%3D%3D&period=30&digits=6&issuer=KeePassXC");
    }

    /// [`fixture_db`], its history unlimited and GitHub's auto-type
    /// [`window_alone`], after `keepassxc-cli edit -u bob-2` on Jira.
    const KEEPASSXC_FIXTURE: &str = "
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
";

    const KDBX3_FIXTURE: &str = "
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
";
}
