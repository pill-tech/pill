//! Password manager sync (VS-1): the owner's sources (`vault.source_*`),
//! the hub's scheduler and reconciler, write-backs to two-way sources, and
//! settling a conflict (`vault.conflict_resolve`).
//!
//! A source's credential and fingerprint key are sealed in `keys.db` under
//! `pill.vault_source.<id>` (never listed, never handed on); its metadata
//! and sync status are the record's (`Workspace::vault_sources`); every
//! item it synced is a sealed vault secret under its namespaced name
//! (`1p/work/github`) with its provenance beside it ([`crate::keys::synced`]).
//!
//! Where a source syncs:
//! - **Hub** (`locality: hub`): the hub runs the provider's adapter itself
//!   ([`hub_registry`]), 24/7.
//! - **Machine pool**: the first machine of its pool that is online, of the
//!   owner's (never a cloud sandbox nor an Agent-Managed server) and says
//!   [`v::VAULT_SYNC_FEATURE`]; one that goes away mid-call is passed over
//!   for the next. With all of them away a due pull waits
//!   (`due_when_online`), its missed slots counted, and runs once as soon
//!   as one comes back.
//!
//! What a pull does to each item ([`reconcile`]): a new one is kept; one
//! changed upstream only is written over; one changed here only (a pending
//! write-back) is kept; one changed on both sides becomes a conflict, never
//! clobbering either; one gone upstream (from a complete listing) is
//! tombstoned at once, unusable, and let go with its policy after
//! [`v::VAULT_TOMBSTONE_GRACE_MS`]. One in a vault the source's credential
//! opens no more is not gone: it is left as it is and the source halts
//! ([`SHARE_NOT_FOUND`]), until the vault is back or the owner's own sync says
//! its items may go (`allow_mass`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use pill_proto::vault::{self as v, ExternalItem, SecretKind, SyncDirection, SyncLocality, SyncMode, SyncState, VaultSource, VaultSourceStatus};
use pill_proto::wire::WritebackOp;
use pill_proto::{Actor, Applied, Command, Envelope, Member, MemberRole, Millis, NodeId, Output, Rejected, Workspace, WORKSPACE_KEY};
use pill_vault_sync as vs;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::keys::synced::{Provenance, QueuedWriteback};
use crate::keys::vault_lock::{is_vault_locked_err, VaultSecretKey};
use crate::keys::{Keys, Typed};
use crate::way_in::WayIn;

/// How often the hub looks for a source due (a pull, a write-back, a
/// machine back): every minute.
pub const VAULT_SYNC_TICK_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// How many times a write-back is tried before it is marked failed.
pub const WRITEBACK_TRIES_MOST: u32 = 5;

/// The feature Dashlane waits for: where the hub does not say it, none is
/// found, added or synced (its CLI never run for a sync); one kept from
/// before is still listed and disconnected.
pub const DASHLANE_FEATURE: &str = "vault_sync_dashlane";

/// What a sync or a new source of Dashlane is refused with where
/// [`DASHLANE_FEATURE`] is off.
const DASHLANE_OFF: &str = "Dashlane is not available yet";

/// What a sync or a new source of Apple Passwords is refused with, always:
/// Apple lets nothing list what it keeps. One kept from before is still
/// listed and disconnected.
const APPLE_PASSWORDS_OFF: &str = "Apple Passwords is not offered for Vault sync";

/// Whether the hub answers `command` here, as the vault's (`crate::vault`).
pub(crate) fn is_vault_sync_command(command: &Command) -> bool {
    matches!(
        command,
        Command::VaultSourceProbe(_) | Command::VaultSourceAdd(_) | Command::VaultSourceUpdate(_) | Command::VaultSourceDelete(_) | Command::VaultSourceSync(_) | Command::VaultConflictResolve(_)
    )
}

// ------------------------------------------------------------- adapters

/// The adapters the hub runs itself (a `locality: hub` source): every
/// provider's own, swapped whole by a test.
fn registry_cell() -> &'static RwLock<Arc<vs::ProviderRegistry>> {
    static REGISTRY: OnceLock<RwLock<Arc<vs::ProviderRegistry>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(Arc::new(vs::ProviderRegistry::with_defaults())))
}

/// The hub's own adapters, as they are now.
pub(crate) fn hub_registry() -> Arc<vs::ProviderRegistry> {
    registry_cell().read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Whether `provider` runs where a source of `locality` syncs, as its
/// adapter says.
fn runs_at(provider: v::VaultProvider, locality: SyncLocality) -> bool {
    hub_registry().get(provider).is_some_and(|adapter| adapter.capabilities().runs_at(locality))
}

/// The error of a source kept where its provider does not run (from before
/// that was refused): told apart from a machine that is away
/// (`machine_away`) and a CLI not installed (`provider_unavailable`), which
/// mend themselves. It halts the source
/// ([`WayIn::note_misplaced`]) until the owner moves it.
const LOCALITY_MISMATCH: &str = "locality_mismatch";

/// The error of a source with items in a vault its credential opens no more,
/// as an adapter says it of one item too. It halts the source
/// ([`v::error_halts`]).
const SHARE_NOT_FOUND: &str = "share_not_found";

/// Whether `provider` is one the hub knows that never runs where a source
/// of `locality` syncs.
fn misplaced(provider: v::VaultProvider, locality: SyncLocality) -> bool {
    hub_registry().get(provider).is_some_and(|adapter| !adapter.capabilities().runs_at(locality))
}

/// `status` of `source` once a run of it failed at `now` with `code`:
/// halted where `halts`, or where the code alone says so.
fn failed(status: &mut VaultSourceStatus, source: &VaultSource, code: &str, halts: bool, now: Millis) {
    let code = if v::error_code_ok(code) { code } else { "provider_error" };
    status.consecutive_failures = status.consecutive_failures.saturating_add(1);
    // A manual source is never retried unattended (VS-1R R2-4).
    status.next_pull_at = match source.schedule {
        v::SyncSchedule::Manual => None,
        _ => Some(now + v::retry_backoff_ms(status.consecutive_failures)),
    };
    status.due_when_online = false;
    status.halted = halts || v::error_halts(code);
    status.last_error_code = Some(code.to_owned());
    status.last_error_at = Some(now);
}

/// Refuses a source kept where its provider does not run.
fn syncs_at(provider: v::VaultProvider, locality: SyncLocality) -> Result<(), Rejected> {
    if runs_at(provider, locality) {
        return Ok(());
    }
    Err(Rejected::invalid(match locality {
        SyncLocality::Hub => format!("{} syncs on the owner's machines, not on the hub: `locality: machine_pool`", provider.label()),
        SyncLocality::MachinePool => format!("{} syncs on the hub, not on the owner's machines: `locality: hub`", provider.label()),
    }))
}

/// Refuses a live-fetch source of a manager that fetches no item by itself
/// (a KeePassXC database): what it synced would be kept with
/// no value, and never have one when used.
fn fetches_live(provider: v::VaultProvider) -> Result<(), Rejected> {
    if hub_registry().get(provider).is_some_and(|adapter| !adapter.capabilities().supports_jit) {
        return Err(Rejected::invalid(format!("{} fetches no item when it is used: `mode: mirror`", provider.label())));
    }
    Ok(())
}

/// Whether what `source`'s last pull read is only read, whatever its
/// provider can (a KDBX 3 database, one with attachments): nothing is
/// changed or deleted here that could not be written back there. Told anew
/// by each pull; before the first, not known.
fn reads_alone(source: &VaultSource) -> bool {
    source.status.last_pull_at.is_some() && !source.status.supports_writeback
}

/// Puts `registry` in place of the hub's adapters: for tests alone.
#[doc(hidden)]
pub fn set_hub_registry_for_tests(registry: vs::ProviderRegistry) {
    *registry_cell().write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(registry);
}

/// The sources syncing now: a second run of one waits its turn (a tick
/// and the owner's `Sync now` at once).
fn running() -> &'static Mutex<HashSet<String>> {
    static RUNNING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// Holds a source's run, let go when dropped.
struct Running(String);

impl Running {
    fn take(id: &str) -> Option<Running> {
        let mut held = running().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.insert(id.to_owned()).then(|| Running(id.to_owned()))
    }
}

impl Running {
    /// The source's run, once any other ends (a save, a delete or a
    /// conflict's settling waits for a sync under way, never races it).
    async fn wait(id: &str) -> Result<Running, Rejected> {
        let began = std::time::Instant::now();
        loop {
            if let Some(held) = Running::take(id) {
                return Ok(held);
            }
            if began.elapsed() > RUN_WAIT_MOST {
                return Err(Rejected::invalid("a sync of this source is under way: try again in a moment"));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

/// A source's write-back runs that failed, in a row.
struct FailedRuns {
    /// How many, to [`FAILED_RUNS_MOST`].
    runs: u32,
    /// What the last was refused with: whose error the source tells.
    code: String,
}

/// The most a source's failed runs count to: tried every 4 hours from then on
/// ([`v::retry_backoff_ms`]), as one tried for the last time but one is.
const FAILED_RUNS_MOST: u32 = WRITEBACK_TRIES_MOST - 1;

/// Each source's failed runs. This process's alone: after a restart the wait
/// begins again from the tries its write-backs keep ([`push_due`]).
fn failed_runs() -> std::sync::MutexGuard<'static, HashMap<String, FailedRuns>> {
    static FAILED: OnceLock<Mutex<HashMap<String, FailedRuns>>> = OnceLock::new();
    FAILED.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How many of `source_id`'s write-back runs failed in a row.
fn failed_runs_of(source_id: &str) -> u32 {
    failed_runs().get(source_id).map_or(0, |failed| failed.runs)
}

/// How long a change waits for a source's sync under way.
const RUN_WAIT_MOST: std::time::Duration = std::time::Duration::from_secs(240);

/// How long a call to an adapter the hub runs itself may take.
pub const HUB_ADAPTER_WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// A test's bound on the hub's adapter calls, in ms (0: [`HUB_ADAPTER_WAIT`]).
static ADAPTER_WAIT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long a call to an adapter the hub runs itself may take now.
pub(crate) fn hub_adapter_wait() -> std::time::Duration {
    match ADAPTER_WAIT_MS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => HUB_ADAPTER_WAIT,
        ms => std::time::Duration::from_millis(ms),
    }
}

/// Bounds the hub's adapter calls to `ms` (0: the default): for tests alone.
#[doc(hidden)]
pub fn set_hub_adapter_wait_for_tests(ms: u64) {
    ADAPTER_WAIT_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
}

/// Woken when a machine that syncs comes back: the scheduler looks for
/// sources owed a pull at once, not at its next minute (VS-1 P2-9).
fn kicked() -> &'static tokio::sync::Notify {
    static KICK: OnceLock<tokio::sync::Notify> = OnceLock::new();
    KICK.get_or_init(tokio::sync::Notify::new)
}

/// A machine saying [`v::VAULT_SYNC_FEATURE`] came back: the scheduler
/// looks again now.
pub fn kick() {
    kicked().notify_one();
}

/// Waits for a [`kick`].
pub async fn kicked_wait() {
    kicked().notified().await;
}

/// If a source has at least this many live items, a complete pull missing
/// more than [`MASS_TOMBSTONE_SHARE`] percent of them at once tombstones
/// none until the owner says a sync may (`allow_mass`).
pub const MASS_TOMBSTONE_FLOOR: usize = 20;
pub const MASS_TOMBSTONE_SHARE: usize = 80;

impl Drop for Running {
    fn drop(&mut self) {
        running().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.0);
    }
}

// ---------------------------------------------------- a source's secrets

/// What is sealed for a source: its fingerprint key (hex) and the
/// provider's credential. Wiped when dropped.
#[derive(Serialize, Deserialize, Default)]
struct SourceSealed {
    v: u8,
    salt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential: Option<String>,
}

impl Drop for SourceSealed {
    fn drop(&mut self) {
        self.salt.zeroize();
        if let Some(credential) = self.credential.as_mut() {
            credential.zeroize();
        }
    }
}

/// A source's secrets, opened for one sync: the fingerprint key, as bytes
/// and as hex, and the credential.
pub(crate) struct Opened {
    pub salt: Zeroizing<Vec<u8>>,
    pub salt_hex: Zeroizing<String>,
    pub credential: Option<Zeroizing<String>>,
}

impl Opened {
    fn secrets(&self) -> vs::SourceSecrets {
        vs::SourceSecrets { salt: self.salt.clone(), credential: self.credential.clone() }
    }
}

/// Seals a source's secrets: a new fingerprint key unless one is kept,
/// and `credential` when given (else the one kept stays).
pub(crate) fn seal_source(keys: &Keys, id: &str, credential: Option<&str>, now: Millis) -> Result<(), String> {
    let name = v::source_secret_name(id);
    let kept: Option<SourceSealed> = keys.try_secret_raw(&name)?.and_then(|(text, _)| {
        let text = Zeroizing::new(text);
        serde_json::from_str(&text).ok()
    });
    let mut sealed = kept.unwrap_or_default();
    sealed.v = 1;
    if sealed.salt.is_empty() {
        sealed.salt = crate::keys::random_hex(32)?;
    }
    if let Some(credential) = credential {
        sealed.credential = Some(credential.to_owned());
    }
    let text = Zeroizing::new(serde_json::to_string(&sealed).map_err(|err| err.to_string())?);
    keys.put_hub_secret(&name, &text, now)?;
    Ok(())
}

/// A source's secrets opened, or why not.
pub(crate) fn open_source(keys: &Keys, id: &str) -> Result<Opened, String> {
    let name = v::source_secret_name(id);
    let (text, _) = keys.try_secret_raw(&name)?.ok_or("the source's key is not kept: connect it again")?;
    let text = Zeroizing::new(text);
    let sealed: SourceSealed = serde_json::from_str(&text).map_err(|_| "the source's key could not be read".to_owned())?;
    let salt = vs::hash::unhex(&sealed.salt).ok_or("the source's key could not be read")?;
    Ok(Opened { salt, salt_hex: Zeroizing::new(sealed.salt.clone()), credential: sealed.credential.clone().map(Zeroizing::new) })
}

// --------------------------------------------- items, sealed and back

/// An item as the hub keeps it: its sealed value, what is noted of it,
/// and the item read back from what is sealed (so every fingerprint is of
/// one representation). None for an item with nothing to keep.
pub(crate) struct Normal {
    pub sealed: Zeroizing<String>,
    pub typed: Typed,
    pub item: ExternalItem,
}

/// A label one line of at most 80 characters: a manager's own trimmed.
fn label_of(item: &ExternalItem) -> String {
    let label: String = item.label.chars().filter(|c| !c.is_control() && !is_format(*c)).take(v::SECRET_LABEL_MOST).collect();
    let label = label.trim().to_owned();
    if v::label_ok(&label) {
        label
    } else {
        "Login".to_owned()
    }
}

/// Zero widths, bidi controls and the like: never in a label.
fn is_format(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// An upstream item normalized into what is kept: a login (v2) where it
/// has a password, else a TOTP key where it has one; anything else is
/// skipped (`Err`, a fixed reason).
pub(crate) fn normalize(item: &ExternalItem) -> Result<Normal, &'static str> {
    normalize_for(item, SyncMode::Mirror)
}

/// [`normalize`] for a pull in `mode`: a `jit_metadata` one keeps a login
/// or a TOTP key with no value read (VS-1R3 X1), as its metadata alone
/// (its username, urls and whether it has a TOTP key): never a stand-in
/// value. Its values are fetched when used.
pub(crate) fn normalize_for(item: &ExternalItem, mode: SyncMode) -> Result<Normal, &'static str> {
    let has_totp = item.totp_uri.as_deref().is_some_and(|uri| !uri.trim().is_empty());
    if mode == SyncMode::JitMetadata && item.password.is_empty() && !has_totp {
        return metadata_alone(item);
    }
    let label = label_of(item);
    if !item.password.is_empty() {
        let mut given = crate::vault::PasswordIn::default();
        given.username = item.username.clone();
        given.password = item.password.clone();
        given.urls = item.urls.clone();
        given.totp_uri = item.totp_uri.clone().unwrap_or_default();
        given.notes = item.notes.clone().unwrap_or_default();
        let (sealed, meta) = match crate::vault::login_checked(&given, true) {
            Ok(done) => done,
            // A TOTP key that does not read is left out, the login kept.
            Err(_) if !given.totp_uri.is_empty() => {
                given.totp_uri.zeroize();
                given.totp_uri.clear();
                crate::vault::login_checked(&given, true).map_err(|_| "unreadable")?
            }
            Err(_) => return Err("unreadable"),
        };
        let typed = Typed { kind: SecretKind::Password, label: Some(label), meta: Some(meta) };
        let item = item_of(&sealed, &item.external_id, &typed).ok_or("unreadable")?;
        return Ok(Normal { sealed, typed, item });
    }
    if let Some(uri) = item.totp_uri.as_deref().filter(|uri| !uri.trim().is_empty()) {
        let parsed = crate::vault::parse(SecretKind::Totp, uri, Some(&label), &[]).map_err(|_| "unreadable")?;
        let item = item_of(&parsed.value, &item.external_id, &parsed.typed).ok_or("unreadable")?;
        return Ok(Normal { sealed: parsed.value, typed: parsed.typed, item });
    }
    Err("empty")
}

/// A login's change (`sealed`, checked) with what the owner's client
/// never sees kept from the login it changes (`kept`): its notes and TOTP
/// key, where the change leaves them out or blank. Sealed again with its
/// metadata; None when there is nothing to keep.
pub(crate) fn login_with_unshown_kept(sealed: &str, kept: &str) -> Result<Option<(Zeroizing<String>, serde_json::Value)>, String> {
    let Ok(kept) = serde_json::from_str::<crate::vault::PasswordIn>(kept) else { return Ok(None) };
    let mut merged: crate::vault::PasswordIn = serde_json::from_str(sealed).map_err(|_| "the changed login is no login".to_owned())?;
    let mut carried = false;
    if merged.totp_uri.trim().is_empty() && !kept.totp_uri.trim().is_empty() {
        merged.totp_uri.clone_from(&kept.totp_uri);
        carried = true;
    }
    if merged.notes.trim().is_empty() && !kept.notes.trim().is_empty() {
        merged.notes.clone_from(&kept.notes);
        carried = true;
    }
    if !carried {
        return Ok(None);
    }
    crate::vault::login_checked(&merged, true).map(Some)
}

/// A `jit_metadata` item with no value read, kept as its metadata alone: a
/// login (its username and urls) or a TOTP key told by its kind; anything
/// else is skipped.
fn metadata_alone(item: &ExternalItem) -> Result<Normal, &'static str> {
    let label = label_of(item);
    let username: String = item.username.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    match item.kind {
        SecretKind::Password => {
            let mut urls: Vec<String> = Vec::new();
            for url in item.urls.iter().filter_map(|url| vs::normalize_url(url)) {
                if !urls.contains(&url) && urls.len() < crate::vault::LOGIN_URLS_MOST {
                    urls.push(url);
                }
            }
            let meta = v::LoginMeta { username: username.clone(), url: urls.first().cloned().unwrap_or_default(), domains: vs::domain::domains_of(&urls), urls: urls.clone(), has_totp: false };
            let typed = Typed { kind: SecretKind::Password, label: Some(label.clone()), meta: serde_json::to_value(meta).ok() };
            let kept = ExternalItem::new(item.external_id.clone(), label).with(|i| {
                i.kind = SecretKind::Password;
                i.username = username;
                i.urls = urls;
            });
            Ok(Normal { sealed: Zeroizing::new(JIT_SEALED.to_owned()), typed, item: kept })
        }
        SecretKind::Totp => {
            let typed = Typed { kind: SecretKind::Totp, label: Some(label.clone()), meta: Some(serde_json::json!({ "account": username })) };
            let kept = ExternalItem::new(item.external_id.clone(), label).with(|i| i.kind = SecretKind::Totp);
            Ok(Normal { sealed: Zeroizing::new(JIT_SEALED.to_owned()), typed, item: kept })
        }
        _ => Err("empty"),
    }
}

/// Whether `provider` writes back under a source's settings, and under
/// each pool machine's own over them (VS-1R3 N2).
fn writes_back_everywhere(provider: v::VaultProvider, settings: &std::collections::BTreeMap<String, String>, node_settings: &std::collections::BTreeMap<NodeId, std::collections::BTreeMap<String, String>>) -> bool {
    let registry = hub_registry();
    let Some(adapter) = registry.get(provider) else { return true };
    adapter.writes_back(&v::effective_settings(settings, node_settings, None)) && node_settings.keys().all(|node| adapter.writes_back(&v::effective_settings(settings, node_settings, Some(node))))
}

/// Whether nothing of `source` is written back wherever it syncs: neither
/// under its own settings nor under any machine's over them. Two-way all the
/// same, it was kept so before its manager stopped writing back (VS-4R1 #7).
fn writes_back_nowhere(provider: v::VaultProvider, settings: &std::collections::BTreeMap<String, String>, node_settings: &std::collections::BTreeMap<NodeId, std::collections::BTreeMap<String, String>>) -> bool {
    let registry = hub_registry();
    let Some(adapter) = registry.get(provider) else { return false };
    !adapter.writes_back(&v::effective_settings(settings, node_settings, None)) && !node_settings.keys().any(|node| adapter.writes_back(&v::effective_settings(settings, node_settings, Some(node))))
}

/// A source's scope as kept: each vault named trimmed (VS-2E), so
/// ` FOLDERhome ` is the folder it names. A blank one stays blank, refused
/// as it was, never dropped to widen the scope to every vault.
fn trim_scope(scope: &mut v::VaultSourceScope) {
    for vault in &mut scope.vaults {
        let trimmed = vault.trim();
        if trimmed.len() != vault.len() {
            *vault = trimmed.to_owned();
        }
    }
}

/// The manager's vault an upstream item is in, kept beside it (VS-1R3 X3):
/// one line, at most a label's length; none when it names none.
fn vault_of(item: &ExternalItem) -> Option<String> {
    let vault = item.vault.as_deref()?.trim();
    (!vault.is_empty() && v::label_ok(vault)).then(|| vault.to_owned())
}

/// Upstream's side of a conflict as safe metadata alone (VS-1R3): its label,
/// username and urls (normalized), as JSON; never a password, note or TOTP
/// key.
fn upstream_meta_of(item: &ExternalItem) -> Option<String> {
    let mut urls: Vec<String> = Vec::new();
    for url in vs::urls_kept(&item.urls) {
        if !urls.contains(&url) {
            urls.push(url);
        }
    }
    let username: String = item.username.trim().chars().filter(|c| !c.is_control()).take(200).collect();
    serde_json::to_string(&serde_json::json!({ "label": label_of(item), "username": username, "urls": urls })).ok()
}

/// What a `jit_metadata` source seals for an item: a marker no use opens.
const JIT_SEALED: &str = r#"{"v":2,"kind":"jit"}"#;

/// The item a kept value reads as, for its fingerprint and a write-back.
pub(crate) fn item_of(sealed: &str, external_id: &str, typed: &Typed) -> Option<ExternalItem> {
    let label = typed.label.clone().unwrap_or_default();
    match typed.kind {
        SecretKind::Password => {
            let login: crate::vault::PasswordIn = serde_json::from_str(sealed).ok()?;
            Some(ExternalItem::new(external_id, label).with(|i| {
                i.kind = SecretKind::Password;
                i.username = login.username.clone();
                i.password = login.password.clone();
                i.urls = login.all_urls();
                i.totp_uri = Some(login.totp_uri.clone()).filter(|uri| !uri.is_empty());
                i.notes = Some(login.notes.clone()).filter(|notes| !notes.is_empty());
            }))
        }
        SecretKind::Totp => {
            // The canonical sealed key stands for its URI: the same key
            // gives the same fingerprint whichever way it was written.
            Some(ExternalItem::new(external_id, label).with(|i| {
                i.kind = SecretKind::Totp;
                i.totp_uri = Some(sealed.to_owned());
            }))
        }
        _ => None,
    }
}

/// Each field's keyed fingerprint (field to fingerprint), as JSON: kept at
/// a sync, so a write-back is told which fields changed since.
pub(crate) fn field_hashes(salt: &[u8], item: &ExternalItem) -> String {
    let mut out = std::collections::BTreeMap::new();
    for field in v::ItemField::ALL {
        let text: String = match field {
            v::ItemField::Label => item.label.trim().to_owned(),
            v::ItemField::Username => item.username.trim().to_owned(),
            v::ItemField::Password => item.password.clone(),
            v::ItemField::Urls => url_keys(&item.urls).join("\n"),
            v::ItemField::TotpUri => item.totp_uri.clone().unwrap_or_default(),
            v::ItemField::Notes => item.notes.clone().unwrap_or_default(),
            v::ItemField::Unknown => continue,
        };
        out.insert(format!("{field:?}"), field_hash(salt, field, &Zeroizing::new(text)));
    }
    serde_json::to_string(&out).unwrap_or_default()
}

/// One field's keyed fingerprint, of its text.
fn field_hash(salt: &[u8], field: v::ItemField, text: &str) -> String {
    let mut message = Zeroizing::new(Vec::with_capacity(text.len() + 16));
    message.extend_from_slice(format!("{field:?}\u{0}").as_bytes());
    message.extend_from_slice(text.as_bytes());
    vs::hash::hmac_sha256(salt, &message).iter().map(|b| format!("{b:02x}")).collect()
}

/// Urls as they are fingerprinted: normalized, sorted, each once.
fn url_keys(urls: &[String]) -> Vec<String> {
    let mut urls: Vec<String> = urls.iter().map(|url| vs::normalize_url(url).unwrap_or_else(|| url.trim().to_owned())).collect();
    urls.sort();
    urls.dedup();
    urls
}

/// The most urls [`urls_as_synced`] looks among: each more doubles it.
const URLS_LOOKED_AMONG: usize = 12;

/// Those of `urls` that were all the item's urls at its last sync, by the
/// fingerprint kept of them then (`synced`: [`field_hashes`]), the only thing
/// noted of them. None where there are no such: one it had is not in `urls`.
fn urls_as_synced(salt: &[u8], urls: &[String], synced: &str) -> Option<Vec<String>> {
    let synced: std::collections::BTreeMap<String, String> = serde_json::from_str(synced).ok()?;
    let synced = synced.get(&format!("{:?}", v::ItemField::Urls))?;
    let urls = url_keys(urls);
    (0u32..1 << urls.len().min(URLS_LOOKED_AMONG)).find_map(|picked| {
        let some: Vec<&str> = urls.iter().enumerate().filter(|(n, _)| *n < URLS_LOOKED_AMONG && picked & (1 << n) != 0).map(|(_, url)| url.as_str()).collect();
        (field_hash(salt, v::ItemField::Urls, &some.join("\n")) == *synced).then(|| some.into_iter().map(str::to_owned).collect())
    })
}

/// The fields of `item` changed since `kept` (fingerprints from its last
/// sync); every one when none were kept.
pub(crate) fn changed_fields(salt: &[u8], item: &ExternalItem, kept: Option<&str>) -> std::collections::BTreeSet<v::ItemField> {
    let now: std::collections::BTreeMap<String, String> = serde_json::from_str(&field_hashes(salt, item)).unwrap_or_default();
    let before: Option<std::collections::BTreeMap<String, String>> = kept.and_then(|text| serde_json::from_str(text).ok());
    v::ItemField::ALL.into_iter().filter(|field| before.as_ref().is_none_or(|before| before.get(&format!("{field:?}")) != now.get(&format!("{field:?}")))).collect()
}

// ------------------------------------------------------------ reconcile

/// What a pull did, in counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reconciled {
    pub pulled: u32,
    pub added: u32,
    pub changed: u32,
    pub unchanged: u32,
    pub conflicts: u32,
    pub tombstoned: u32,
    pub restored: u32,
    pub skipped: u32,
    /// Names let go after their grace (their policies are let go too).
    pub pruned: Vec<String>,
    /// Too many missing at once: none tombstoned (the mass guard).
    pub guarded: bool,
    /// Items are kept of a vault the pull did not list ([`in_lost_vault`]):
    /// each left as it was.
    pub missing_vault: bool,
}

/// The name a new item is kept under: its namespaced name, told apart by
/// its id's digest when taken.
fn new_name(keys: &Keys, source: &VaultSource, item: &ExternalItem, label: &str) -> Option<String> {
    let plain = vs::vault_key(source.provider, item.vault.as_deref(), label);
    if !keys.secret_kept(&plain) {
        return Some(plain);
    }
    let told = vs::keys::vault_key_disambiguated(source.provider, item.vault.as_deref(), label, &source.id, &item.external_id);
    (!keys.secret_kept(&told)).then_some(told)
}

/// Proton Pass's items kept under an id from before ids were a vault's
/// (`<share_id>:<item_id>`, or `<item_id>` alone), given the one the pull
/// says (`<vault_id>:<item_id>`): the same item, so its name, its policy and
/// what it owes upstream stay. Before anything of the pull is taken, so an item
/// it could not read, or one whose delete is owed, is moved too.
///
/// Only where the item id tells one from one: a single new id in the pull ends
/// with it, and a single item kept, itself not in the pull by its own id. Of
/// several kept, one gone upstream already is no other's rival (what an
/// earlier change of token left behind: let go, or in conflict where it was
/// edited here). While the pull is not every item,
/// one said to be in another vault may only be hidden, and is left alone.
fn adopt_vault_ids(keys: &Keys, source: &VaultSource, items: &[ExternalItem], complete: bool) -> Result<(), String> {
    if source.provider != v::VaultProvider::ProtonPass {
        return Ok(());
    }
    let rows = keys.synced_items(&source.id);
    let kept: HashSet<&str> = rows.iter().map(|(_, prov)| prov.external_id.as_str()).collect();
    let pulled: HashSet<&str> = items.iter().map(|item| item.external_id.as_str()).collect();
    // Each item id: the new ids of the pull that end with it, and the items
    // kept that do and are not in the pull.
    let mut new: HashMap<&str, HashMap<&str, &ExternalItem>> = HashMap::new();
    for item in items {
        let id = item.external_id.as_str();
        if let Some((_, item_id)) = id.split_once(':').filter(|_| !kept.contains(id)) {
            new.entry(item_id).or_default().insert(id, item);
        }
    }
    let mut old: HashMap<&str, Vec<&(String, Provenance)>> = HashMap::new();
    for row in rows.iter().filter(|(_, prov)| !pulled.contains(prov.external_id.as_str())) {
        let id = row.1.external_id.as_str();
        old.entry(id.split_once(':').map_or(id, |(_, item_id)| item_id)).or_default().push(row);
    }
    for (item_id, named) in new {
        let mut named = named.into_iter();
        let (Some((external_id, upstream)), None) = (named.next(), named.next()) else { continue };
        let Some(rows) = old.get(item_id) else { continue };
        let live: Vec<&(String, Provenance)> = rows.iter().copied().filter(|(_, prov)| prov.sync_state != SyncState::Tombstoned).collect();
        let there: Vec<&(String, Provenance)> = live.iter().copied().filter(|(_, prov)| prov.external_hash.is_some()).collect();
        let (name, prov) = match (rows.as_slice(), live.as_slice(), there.as_slice()) {
            ([only], _, _) | (_, [only], _) | (_, _, [only]) => *only,
            _ => continue,
        };
        let same_vault = match (prov.vault.as_deref(), vault_of(upstream)) {
            (Some(was), Some(now)) => was.eq_ignore_ascii_case(&now),
            _ => true,
        };
        if complete || same_vault {
            keys.set_provenance(name, &Provenance { external_id: external_id.to_owned(), ..prov.clone() })?;
        }
    }
    Ok(())
}

/// Whether an item kept as `prov` is of a vault the pull did not list, where
/// the pull tells (`listed`: [`vs::PullBatch::vaults_listed`]): its own, or
/// any, for one whose id names none.
fn vault_unlisted(prov: &Provenance, listed: Option<&BTreeSet<String>>) -> bool {
    listed.is_some_and(|listed| match prov.external_id.split_once(':') {
        Some((vault, _)) => !listed.contains(vault.trim()),
        None => listed.is_empty(),
    })
}

/// Whether `source` is set up to leave out the vault an item is kept from: the
/// owner narrowed its scope, or named another in its settings, so the pull
/// never asked for it. By the vault's name as last synced; one not known is
/// not said to be left out.
fn vault_left_out(source: &VaultSource, prov: &Provenance) -> bool {
    let Some(vault) = prov.vault.as_deref().map(str::trim).filter(|vault| !vault.is_empty()) else { return false };
    let mut scoped = source.scope.vaults.iter().map(|name| name.trim()).filter(|name| !name.is_empty()).peekable();
    if scoped.peek().is_some() && !scoped.any(|name| name.eq_ignore_ascii_case(vault)) {
        return true;
    }
    let settings = v::effective_settings(&source.settings, &source.node_settings, None);
    let id = prov.external_id.split_once(':').map(|(id, _)| id.trim());
    settings.get("vault").map(|named| named.trim()).filter(|named| !named.is_empty()).is_some_and(|named| !named.eq_ignore_ascii_case(vault) && id != Some(named))
}

/// Whether an edit made here met a delete upstream: a conflict with nothing
/// there, the owner's to settle.
fn gone_in_conflict(prov: &Provenance) -> bool {
    prov.sync_state == SyncState::Conflict && prov.external_hash.is_none()
}

/// Whether an item not in a whole pull is of a vault the source's credential
/// opens no more, so nothing is known of it: never one the owner left out,
/// nor one known to be gone already (which would else halt its source at
/// every pull once its vault is let go).
fn in_lost_vault(source: &VaultSource, prov: &Provenance, listed: Option<&BTreeSet<String>>) -> bool {
    !prov.tombstoned() && !gone_in_conflict(prov) && vault_unlisted(prov, listed) && !vault_left_out(source, prov)
}

/// Proton Pass's logins moved to another vault: it gives one so moved a new
/// id there, so the item kept is given that id and vault, and its name, its
/// policy and what it owes upstream stay. Before anything of the pull is taken.
///
/// Only by the fingerprint both have, and only where that tells one from one:
/// a single item kept that is in the pull no more, from a vault the pull read
/// (one it did not may have it still), and a single new one, in another vault.
fn adopt_moved_proton_items(keys: &Keys, source: &VaultSource, pulled: &PulledItems<'_>) -> Result<(), String> {
    if source.provider != v::VaultProvider::ProtonPass || !pulled.complete {
        return Ok(());
    }
    let rows = keys.synced_items(&source.id);
    let kept: HashSet<&str> = rows.iter().map(|(_, prov)| prov.external_id.as_str()).collect();
    let ids: HashSet<&str> = pulled.items.iter().map(|item| item.external_id.as_str()).collect();
    let mut vanished: HashMap<&str, Vec<&(String, Provenance)>> = HashMap::new();
    for row in &rows {
        let prov = &row.1;
        let from_read = pulled.vaults_listed.is_none_or(|listed| prov.external_id.split_once(':').is_some_and(|(vault, _)| listed.contains(vault.trim())));
        if prov.tombstoned() || gone_in_conflict(prov) || ids.contains(prov.external_id.as_str()) || !from_read {
            continue;
        }
        if let Some(hash) = prov.synced_hash.as_deref() {
            vanished.entry(hash).or_default().push(row);
        }
    }
    if vanished.is_empty() {
        return Ok(());
    }
    let mut new: HashMap<String, Vec<&ExternalItem>> = HashMap::new();
    for item in pulled.items {
        if item.external_id.trim().is_empty() || kept.contains(item.external_id.as_str()) || !vs::scope_takes(&source.scope, item) {
            continue;
        }
        if let Ok(normal) = normalize_for(item, source.mode) {
            new.entry(vs::item_hash(pulled.salt, &normal.item)).or_default().push(item);
        }
    }
    for (hash, rows) in vanished {
        let ([(name, prov)], Some([upstream])) = (rows.as_slice(), new.get(hash).map(Vec::as_slice)) else { continue };
        let vault = vault_of(upstream);
        // An id from before begins with a share's, which differs from its own
        // vault's: with no list of vaults to tell them by, their names do.
        let named_apart = prov.vault != vault;
        let moved = match (prov.external_id.split_once(':'), upstream.external_id.split_once(':')) {
            (Some((was, _)), Some((now, _))) => was != now && (named_apart || pulled.vaults_listed.is_some()),
            _ => named_apart,
        };
        if moved {
            keys.set_provenance(name, &Provenance { external_id: upstream.external_id.clone(), vault, ..prov.clone() })?;
        }
    }
    Ok(())
}

/// One pulled batch reconciled into the vault (see the module's notes).
/// `complete`: the batch is every item in scope, so one not in it is gone.
/// `allow_mass`: the owner said so of this sync, which tombstones however many are
/// missing (else more than [`MASS_TOMBSTONE_SHARE`]% of a source's live
/// items missing at once tombstones none: `guarded`), and lets go of those in
/// a vault the pull did not list (else each is left as it is:
/// `missing_vault`).
///
/// `key`: the vault's, of the owner's own unlocked screen that asked for
/// this pull; none of a scheduled one's.
pub(crate) fn reconcile(keys: &Keys, source: &VaultSource, pulled: &PulledItems<'_>, allow_mass: bool, key: Option<&VaultSecretKey>, now: Millis) -> Result<Reconciled, String> {
    let PulledItems { salt, items, complete, writeback, vaults_listed } = *pulled;
    adopt_vault_ids(keys, source, items, complete)?;
    adopt_moved_proton_items(keys, source, pulled)?;
    let mut done = Reconciled::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // What was read decides it too: a database only read takes no change.
    let read_only = source.direction == SyncDirection::PullOnly || !writeback;
    for upstream in items {
        if upstream.external_id.trim().is_empty() || !vs::scope_takes(&source.scope, upstream) {
            done.skipped += 1;
            continue;
        }
        done.pulled += 1;
        seen.insert(upstream.external_id.clone());
        let Ok(normal) = normalize_for(upstream, source.mode) else {
            done.skipped += 1;
            continue;
        };
        let upstream_hash = vs::item_hash(salt, &normal.item);
        let upstream_fields = field_hashes(salt, &normal.item);
        let revision = Some(upstream.external_hash.clone()).filter(|rev| !rev.is_empty()).unwrap_or_else(|| upstream_hash.clone());
        let fresh = |state: SyncState| Provenance {
            source_id: source.id.clone(),
            external_id: upstream.external_id.clone(),
            external_hash: Some(revision.clone()),
            synced_hash: Some(upstream_hash.clone()),
            external_updated_at: upstream.external_updated_at,
            synced_at: Some(now),
            read_only,
            sync_state: state,
            tombstoned_at: None,
            field_hashes: Some(upstream_fields.clone()),
            vault: vault_of(upstream),
            upstream_meta: None,
        };
        let Some(name) = keys.synced_name_of(&source.id, &upstream.external_id) else {
            let label = normal.typed.label.clone().unwrap_or_default();
            let Some(name) = new_name(keys, source, upstream, &label) else {
                done.skipped += 1;
                continue;
            };
            // A JIT source keeps metadata alone: no value is sealed.
            let sealed = sealed_for_mode(source, &normal);
            keys.put_synced_secret(&name, &sealed, now, &normal.typed, &fresh(SyncState::Synced))?;
            done.added += 1;
            continue;
        };
        let prov = keys.provenance(&name).unwrap_or_default();
        // Deleted here, its delete owed upstream: left as it is until the
        // write-back runs.
        if prov.tombstoned() && prov.sync_state == SyncState::Pending {
            done.unchanged += 1;
            continue;
        }
        let was_gone = prov.tombstoned();
        let upstream_changed = prov.synced_hash.as_deref() != Some(upstream_hash.as_str());
        let local_changed = matches!(prov.sync_state, SyncState::Pending | SyncState::Failed | SyncState::Conflict);
        match (upstream_changed, local_changed) {
            (false, false) => {
                // Unchanged in what Pill keeps; upstream's revision may have
                // moved (a tag, a field Pill does not keep): it is adopted,
                // so the next write-back is checked against it.
                keys.set_provenance(&name, &fresh(SyncState::Synced))?;
                if was_gone {
                    done.restored += 1;
                } else {
                    done.unchanged += 1;
                }
            }
            (true, false) => {
                let sealed = sealed_for_mode(source, &normal);
                keys.put_synced_secret(&name, &sealed, now, &normal.typed, &fresh(SyncState::Synced))?;
                if was_gone {
                    done.restored += 1;
                } else {
                    done.changed += 1;
                }
            }
            (false, true) => {
                // Changed here alone: kept, its write-back owed. Upstream's
                // revision is noted for that write-back's check.
                let mut kept = prov.clone();
                kept.external_hash = Some(revision.clone());
                kept.vault = vault_of(upstream).or(kept.vault.take());
                kept.read_only = read_only;
                kept.tombstoned_at = None;
                if kept.sync_state == SyncState::Conflict {
                    // Upstream is back where the conflict began: only the
                    // local change is left, owed again.
                    kept.sync_state = SyncState::Pending;
                }
                keys.set_provenance(&name, &kept)?;
                done.unchanged += 1;
            }
            (true, true) => {
                // Locked by the Vault password, whether both made the same
                // change is not known: a conflict, for the owner to settle.
                let local = match keys.secret_for_upkeep(&name, key) {
                    Ok(local) => local,
                    Err(why) if is_vault_locked_err(&why) => None,
                    Err(why) => return Err(why),
                };
                let typed = keys.secret_typed(&name).unwrap_or_default();
                let local_hash = local.as_deref().and_then(|text| item_of(text, &upstream.external_id, &typed)).map(|item| vs::item_hash(salt, &item));
                if local_hash.as_deref() == Some(upstream_hash.as_str()) {
                    // Both sides made the same change: settled.
                    keys.set_provenance(&name, &fresh(SyncState::Synced))?;
                    keys.writeback_done(&source.id, &name)?;
                    done.unchanged += 1;
                } else {
                    // Never clobbered: the local value stays, upstream's
                    // revision is noted, the owner settles it.
                    let mut kept = prov.clone();
                    kept.external_hash = Some(revision.clone());
                    kept.vault = vault_of(upstream).or(kept.vault.take());
                    kept.read_only = read_only;
                    kept.sync_state = SyncState::Conflict;
                    kept.upstream_meta = upstream_meta_of(&normal.item);
                    kept.tombstoned_at = None;
                    keys.set_provenance(&name, &kept)?;
                    done.conflicts += 1;
                }
            }
        }
    }
    // Gone upstream (or out of scope now): unusable at once, kept for the
    // grace so a filter edited back keeps its policies. A local edit owed
    // upstream meanwhile is a conflict, never dropped. Too many gone at
    // once (an adapter that listed nearly nothing) tombstones none until
    // the owner says a sync may (`vault.source_sync`'s `allow_mass`). Those
    // of a vault the credential opens no more are not known to be gone: left
    // whole, and no part of that share, which is of the vaults it does open.
    // The source is as large as it was all the same: they count to the floor.
    let mut synced = keys.synced_items(&source.id);
    if complete && !allow_mass {
        let all = synced.len();
        let all_live = synced.iter().filter(|(_, prov)| !prov.tombstoned()).count();
        synced.retain(|(_, prov)| seen.contains(&prov.external_id) || !in_lost_vault(source, prov, vaults_listed));
        done.missing_vault = synced.len() < all;
        let open: Vec<&(String, Provenance)> = synced.iter().filter(|(_, prov)| !prov.tombstoned()).collect();
        let missing = open.iter().filter(|(_, prov)| !seen.contains(&prov.external_id)).count();
        if all_live >= MASS_TOMBSTONE_FLOOR && missing * 100 > open.len() * MASS_TOMBSTONE_SHARE {
            done.guarded = true;
        }
    }
    for (name, prov) in synced {
        let gone = complete && !done.guarded && !seen.contains(&prov.external_id);
        if gone && !prov.tombstoned() {
            let mut kept = prov.clone();
            // A conflict stays one while upstream is gone (VS-1R R2-1): its
            // local edit stays owed, never let go by a later pull.
            if prov.sync_state == SyncState::Conflict {
                if prov.external_hash.is_some() {
                    kept.external_hash = None;
                    // Upstream's side is gone: nothing of it to compare.
                    kept.upstream_meta = None;
                    keys.set_provenance(&name, &kept)?;
                }
                continue;
            }
            if matches!(prov.sync_state, SyncState::Pending | SyncState::Failed) && keys.writeback_of(&source.id, &name).is_some_and(|queued| queued.op == "upsert") {
                // Edited here, deleted there: the owner settles it.
                kept.sync_state = SyncState::Conflict;
                kept.external_hash = None;
                keys.set_provenance(&name, &kept)?;
                done.conflicts += 1;
                continue;
            }
            kept.sync_state = SyncState::Tombstoned;
            kept.tombstoned_at = Some(now);
            keys.set_provenance(&name, &kept)?;
            keys.writeback_done(&source.id, &name)?;
            done.tombstoned += 1;
            continue;
        }
        if let Some(at) = prov.tombstoned_at {
            if now.saturating_sub(at) >= v::VAULT_TOMBSTONE_GRACE_MS && keys.drop_secret(&name)? {
                done.pruned.push(name);
            }
        }
    }
    Ok(done)
}

/// What is sealed for a normalized item: its value, or for a JIT source
/// its metadata alone (a marker no use opens).
fn sealed_for_mode(source: &VaultSource, normal: &Normal) -> Zeroizing<String> {
    match source.mode {
        SyncMode::Mirror => normal.sealed.clone(),
        SyncMode::JitMetadata => Zeroizing::new(JIT_SEALED.to_owned()),
    }
}

/// A source's counts now, as its status tells them.
pub(crate) fn counts(keys: &Keys, source_id: &str) -> (u32, u32, u32, u32) {
    let items = keys.synced_items(source_id);
    let live = items.iter().filter(|(_, prov)| !prov.tombstoned()).count() as u32;
    let conflicts = items.iter().filter(|(_, prov)| prov.sync_state == SyncState::Conflict).count() as u32;
    let failed = items.iter().filter(|(_, prov)| prov.sync_state == SyncState::Failed).count() as u32;
    let pending = keys.writebacks(source_id).len() as u32;
    (live, conflicts, pending, failed)
}

// ---------------------------------------------------------- the hub's part

/// Where a source's call ran: the hub, or a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ran {
    Hub,
    Node(NodeId),
}

/// Why a sync could not run, a fixed code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotRun(pub &'static str, pub Option<vs::SyncError>);

impl NotRun {
    /// One the hub says itself (`machine_away`, `timed_out`).
    pub(crate) fn new(code: &'static str) -> NotRun {
        NotRun(code, None)
    }

    /// A manager's refusal, its fixed detail kept (VS-1R3 X4).
    pub(crate) fn of(error: vs::SyncError) -> NotRun {
        NotRun(error.code(), Some(error))
    }

    /// A machine's refusal as it said it: its code and fixed detail.
    fn said(code: Option<&str>, detail: Option<&str>) -> NotRun {
        NotRun::of(vs::SyncError::from_wire(code.unwrap_or("provider_error"), detail))
    }

    /// What a status tells of it: its fixed detail where it has one
    /// (`op_edit_unsafe_passkeys`), never collapsed to bare `invalid`.
    pub(crate) fn status_code(&self) -> String {
        self.1.as_ref().map_or_else(|| self.0.to_owned(), vs::SyncError::status_code)
    }

    /// Whether it is of the manager as a whole, so the next write-back is
    /// not sent either ([`vs::SyncError::stops_batch`]; a call that hung).
    pub(crate) fn stops(&self) -> bool {
        self.0 == "timed_out" || self.1.as_ref().is_some_and(vs::SyncError::stops_batch)
    }

    /// Whether trying again cannot change it ([`vs::SyncError::permanent`]).
    pub(crate) fn permanent(&self) -> bool {
        self.1.as_ref().is_some_and(vs::SyncError::permanent)
    }
}

/// What a run did.
#[derive(Clone, Debug, Default)]
pub(crate) struct RunReport {
    pub reconciled: Reconciled,
    pub pushed: u32,
    pub push_conflicts: u32,
    pub failed: u32,
    pub error: Option<String>,
}

impl WayIn {
    /// The owner's source commands (`vault.source_*`,
    /// `vault.conflict_resolve`), owner-only checked first.
    pub(crate) async fn vault_sync_command(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        self.vault_sources_owner_only(&envelope.actor).await?;
        // A credential is taken out before anything is copied.
        let credential = match &mut envelope.command {
            Command::VaultSourceAdd(add) => add.credential.take().map(|key| Zeroizing::new(key.into_inner())),
            Command::VaultSourceUpdate(update) => update.credential.take().map(|key| Zeroizing::new(key.into_inner())),
            _ => None,
        };
        // What Settings changes of the sources is changed, while a Vault
        // password is on, only from a screen it is unlocked on (as
        // `secret.save` is), and what of the vault that opens, it opens
        // with that screen's key alone. A sync asked for runs either way:
        // with no such key, a locked edit stays owed.
        let (token, needed) = match &mut envelope.command {
            Command::VaultSourceAdd(add) => (add.settings_token.take(), true),
            Command::VaultSourceUpdate(update) => (update.settings_token.take(), true),
            Command::VaultSourceDelete(delete) => (delete.settings_token.take(), true),
            Command::VaultConflictResolve(resolve) => (resolve.settings_token.take(), true),
            Command::VaultSourceSync(sync) => (sync.settings_token.take(), false),
            _ => (None, false),
        };
        let key = match self.vault_settings_key(&envelope.actor, token.as_ref()) {
            Ok(key) => key,
            Err(refused) if needed => return Err(refused),
            Err(_) => None,
        };
        let command = envelope.command.clone();
        match command {
            Command::VaultSourceProbe(probe) => self.vault_source_probe(probe).await,
            Command::VaultSourceAdd(add) => self.vault_source_add(envelope, add, credential).await,
            Command::VaultSourceUpdate(update) => self.vault_source_update(envelope, update, credential).await,
            Command::VaultSourceDelete(delete) => self.vault_source_delete(envelope, delete, key.as_deref()).await,
            Command::VaultSourceSync(sync) => self.vault_source_sync(sync, key.as_deref()).await,
            Command::VaultConflictResolve(resolve) => self.vault_conflict_resolve(resolve, key.as_deref()).await,
            _ => Err(Rejected::invalid("not a vault source command")),
        }
    }

    /// The vault source commands, built on the heap.
    pub(crate) fn vault_sync_on_heap(&self, envelope: Envelope) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.vault_sync_command(envelope))
    }

    async fn vault_sources_owner_only(&self, actor: &Actor) -> Result<(), Rejected> {
        let refused = || Rejected::not_allowed("only the workspace's owner connects, syncs or settles a password manager");
        let Actor::Member { member } = actor else { return Err(refused()) };
        let id = member.clone();
        let row = self.record.read_fast(move |store| store.find::<Member>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        match row {
            Some(row) if !row.revoked && row.role == MemberRole::Owner => Ok(()),
            _ => Err(refused()),
        }
    }

    fn vault_sync_done(&self, output: Output) -> Applied {
        Applied { revision: self.record.revision(), events: Vec::new(), output, replayed: false }
    }

    async fn vault_sources(&self) -> Result<Vec<VaultSource>, Rejected> {
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        Ok(ws.map(|ws| ws.vault_sources).unwrap_or_default())
    }

    pub(crate) async fn vault_source(&self, id: &str) -> Result<VaultSource, Rejected> {
        self.vault_sources().await?.into_iter().find(|source| source.id == id.trim()).ok_or_else(|| Rejected::invalid(format!("no source is kept under `{}`", id.trim())))
    }

    /// Whether `node` is a machine of the owner's a source may sync on (or
    /// a login be filled on): connected and saying `feature`, never a cloud
    /// sandbox's link, a node in a sandbox, or a row that is no machine of
    /// the owner's.
    pub(crate) async fn owner_machine_says(&self, node: &NodeId, feature: &str) -> Result<bool, Rejected> {
        let Some(nodes) = self.places.nodes.get() else { return Ok(false) };
        if nodes.is_sandbox_link(node) || nodes.in_sandbox(node) {
            return Ok(false);
        }
        let id = node.clone();
        let row = self.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        if !row.is_some_and(|row| row.is_machine()) {
            return Ok(false);
        }
        Ok(nodes.says(node, feature))
    }

    /// One item's values fetched from its manager now (a `jit_metadata`
    /// source, when it is used), wherever the source syncs: on the hub, or
    /// on one of its pool's machines that is online and fetches live
    /// (VS-1R3 X2), never a cloud sandbox and never the hub for a pool's
    /// source (fail closed: `machine_away`). Named in its vault (X3).
    pub(crate) async fn jit_fetch_item(&self, source: &VaultSource, prov: &Provenance) -> Result<Zeroizing<ExternalItem>, NotRun> {
        let opened = open_source(&self.keys, &source.id).map_err(|_| NotRun::new("source_key_missing"))?;
        match source.locality {
            SyncLocality::Hub => {
                let req = vs::JitFetchRequest {
                    source_id: source.id.clone(),
                    external_id: prov.external_id.clone(),
                    vault: prov.vault.clone(),
                    secrets: opened.secrets(),
                    settings: v::effective_settings(&source.settings, &source.node_settings, None),
                };
                match tokio::time::timeout(hub_adapter_wait(), hub_registry().jit_fetch(SyncLocality::Hub, source.provider, &req)).await {
                    Ok(done) => done.map_err(NotRun::of),
                    Err(_) => Err(NotRun::new("timed_out")),
                }
            }
            SyncLocality::MachinePool => {
                // Before its credential leaves the hub.
                if !runs_at(source.provider, SyncLocality::MachinePool) {
                    return Err(NotRun::new("provider_unavailable"));
                }
                let files = self.files.get().ok_or(NotRun::new("machine_away"))?;
                let mut pool = Vec::new();
                for node in self.pool_online(source).await.map_err(|_| NotRun::new("store_failed"))? {
                    if self.owner_machine_says(&node, v::VAULT_SYNC_JIT_FEATURE).await.unwrap_or(false) {
                        pool.push(node);
                    }
                }
                // The machine that last pulled it first.
                if let Some(active) = &source.status.active_node {
                    if let Some(at) = pool.iter().position(|node| node == active) {
                        let first = pool.remove(at);
                        pool.insert(0, first);
                    }
                }
                for node in pool {
                    let order = pill_proto::wire::VaultSyncJitFetch {
                        id: String::new(),
                        source: source.id.clone(),
                        provider: source.provider,
                        external_id: prov.external_id.clone(),
                        vault: prov.vault.clone(),
                        salt: opened.salt_hex.to_string(),
                        credential: opened.credential.as_ref().map(|c| c.to_string()),
                        settings: v::effective_settings(&source.settings, &source.node_settings, Some(&node)),
                    };
                    match files.vault_sync_jit_fetch(&node, order).await {
                        Ok(mut fetched) if fetched.ok => return fetched.item.take().map(Zeroizing::new).ok_or(NotRun::new("provider_error")),
                        Ok(fetched) => return Err(NotRun::said(fetched.error.as_deref(), fetched.detail.as_deref())),
                        Err(error) if error == crate::files::MACHINE_WENT_AWAY => continue,
                        Err(_) => return Err(NotRun::new("timed_out")),
                    }
                }
                Err(NotRun::new("machine_away"))
            }
        }
    }

    /// A source's pool machines that may sync it now, first first.
    async fn pool_online(&self, source: &VaultSource) -> Result<Vec<NodeId>, Rejected> {
        let mut online = Vec::new();
        for node in &source.machine_pool {
            if self.owner_machine_says(node, v::VAULT_SYNC_FEATURE).await? {
                online.push(node.clone());
            }
        }
        Ok(online)
    }

    /// Why this hub does not sync `provider`, if it does not: Apple
    /// Passwords never, Dashlane until its feature ([`DASHLANE_FEATURE`]).
    fn withheld_reason(&self, provider: v::VaultProvider) -> Option<&'static str> {
        match provider {
            v::VaultProvider::ApplePasswords => Some(APPLE_PASSWORDS_OFF),
            v::VaultProvider::Dashlane if !self.offers_feature(DASHLANE_FEATURE) => Some(DASHLANE_OFF),
            _ => None,
        }
    }

    /// Whether this hub does not sync `provider`
    /// ([`Self::withheld_reason`]).
    fn withheld(&self, provider: v::VaultProvider) -> bool {
        self.withheld_reason(provider).is_some()
    }

    async fn vault_source_probe(&self, probe: v::VaultSourceProbe) -> Result<Applied, Rejected> {
        let mut found = Vec::new();
        if probe.provider.is_some_and(|provider| self.withheld(provider)) {
            return Ok(self.vault_sync_done(Output::VaultSourcesProbed { found }));
        }
        // One withheld is not even asked for: looking for it runs its CLI,
        // which may ask the person at that machine for a finger.
        let registry = hub_registry();
        let asks = |on: SyncLocality| -> Vec<Option<v::VaultProvider>> {
            let of_all = registry.providers();
            if probe.provider.is_some() || !of_all.iter().any(|provider| self.withheld(*provider)) {
                return vec![probe.provider];
            }
            // The hub says of each what it is there; a machine only of its own.
            of_all.into_iter().filter(|provider| !self.withheld(*provider) && (on == SyncLocality::Hub || runs_at(*provider, on))).map(Some).collect()
        };
        if probe.node.is_none() {
            let ctx = vs::ProbeContext::here(true, false);
            let probing = async {
                let mut seen = Vec::new();
                for one in asks(SyncLocality::Hub) {
                    seen.extend(registry.probe_all(&ctx, one).await);
                }
                seen
            };
            if let Ok(hub_found) = tokio::time::timeout(hub_adapter_wait(), probing).await {
                found.extend(hub_found);
            }
        }
        let nodes: Vec<NodeId> = match &probe.node {
            Some(node) => {
                if !self.owner_machine_says(node, v::VAULT_SYNC_FEATURE).await? {
                    return Err(Rejected::invalid("that machine is away, is no machine of the owner's, or its node cannot sync a password manager yet: update it"));
                }
                vec![node.clone()]
            }
            None => {
                let online: Vec<NodeId> = self.places.nodes.get().map(|nodes| nodes.online().into_iter().collect()).unwrap_or_default();
                let mut mine = Vec::new();
                for node in online {
                    if self.owner_machine_says(&node, v::VAULT_SYNC_FEATURE).await? {
                        mine.push(node);
                    }
                }
                mine.sort();
                mine
            }
        };
        if let Some(files) = self.files.get() {
            for node in nodes {
                for provider in asks(SyncLocality::MachinePool) {
                    match files.vault_sync_probe(&node, pill_proto::wire::VaultSyncProbe { id: String::new(), provider, settings: Default::default() }).await {
                        Ok(probed) if probed.ok => found.extend(probed.found.into_iter().map(|mut seen| {
                            seen.node = Some(node.clone());
                            seen
                        })),
                        Ok(_) => {}
                        // Away, or not answering: nor would it the next.
                        Err(_) => break,
                    }
                }
            }
        }
        found.retain(|seen| !self.withheld(seen.provider));
        Ok(self.vault_sync_done(Output::VaultSourcesProbed { found }))
    }

    async fn vault_source_add(&self, envelope: Envelope, mut add: v::VaultSourceAdd, credential: Option<Zeroizing<String>>) -> Result<Applied, Rejected> {
        if add.provider == v::VaultProvider::Unknown {
            let dashlane = if self.withheld(v::VaultProvider::Dashlane) { "" } else { "dashlane, " };
            return Err(Rejected::invalid(format!("`provider` is one of onepassword, bitwarden, proton_pass, keeper, {dashlane}keepassxc")));
        }
        if let Some(why) = self.withheld_reason(add.provider) {
            return Err(Rejected::invalid(why));
        }
        let caps = hub_registry().get(add.provider).map(|adapter| adapter.capabilities());
        syncs_at(add.provider, add.locality)?;
        if add.direction == SyncDirection::TwoWay && (caps.is_some_and(|caps| !caps.supports_writeback) || !writes_back_everywhere(add.provider, &add.settings, &add.node_settings)) {
            return Err(Rejected::invalid(format!("{} is read here, never written back: `direction: pull_only`", add.provider.label())));
        }
        if add.mode == SyncMode::JitMetadata {
            fetches_live(add.provider)?;
        }
        trim_scope(&mut add.scope);
        let id = format!("{}{}", v::VAULT_SOURCE_ID_PREFIX, crate::keys::random_hex(8).map_err(|error| Rejected::Failed { error })?);
        add.id = Some(id.clone());
        add.has_credential = credential.is_some();
        add.credential = None;
        seal_source(&self.keys, &id, credential.as_deref().map(|c| c.as_str()), self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the source's key could not be kept: {error}") })?;
        drop(credential);
        let applied = self.apply_now(Envelope::new(envelope.id.clone(), envelope.actor.clone(), Command::VaultSourceAdd(add))).await;
        if applied.is_err() {
            let _ = self.keys.drop_secret(&v::source_secret_name(&id));
        }
        let applied = applied?;
        eprintln!("pill-hub: the owner connected a password manager as `{id}`");
        Ok(applied)
    }

    async fn vault_source_update(&self, envelope: Envelope, mut update: v::VaultSourceUpdate, credential: Option<Zeroizing<String>>) -> Result<Applied, Rejected> {
        let source = self.vault_source(&update.id).await?;
        let caps = hub_registry().get(source.provider).map(|adapter| adapter.capabilities());
        let settings = update.settings.as_ref().unwrap_or(&source.settings);
        let node_settings = update.node_settings.as_ref().unwrap_or(&source.node_settings);
        // Two-way from before its manager stopped writing back, and no more
        // so by this change: made what it is, never refused for what the
        // owner did not change. One that writes back now, and would not, is
        // still refused below.
        if update.direction.is_none() && source.direction == SyncDirection::TwoWay && writes_back_nowhere(source.provider, &source.settings, &source.node_settings) && writes_back_nowhere(source.provider, settings, node_settings) {
            update.direction = Some(SyncDirection::PullOnly);
        }
        let two_way = update.direction.unwrap_or(source.direction) == SyncDirection::TwoWay;
        // Two-way only where its manager writes back as it is set up (VS-1R3
        // N2): never a mode that reads alone (an export file, `bws`).
        if (update.direction == Some(SyncDirection::TwoWay) && caps.is_some_and(|caps| !caps.supports_writeback)) || (two_way && (update.direction.is_some() || update.settings.is_some() || update.node_settings.is_some()) && !writes_back_everywhere(source.provider, settings, node_settings)) {
            return Err(Rejected::invalid(format!("{} is read here, never written back as it is set up: `direction: pull_only`", source.provider.label())));
        }
        // Only where it is changed to, as with `locality` below.
        if update.mode == Some(SyncMode::JitMetadata) {
            fetches_live(source.provider)?;
        }
        if let Some(scope) = update.scope.as_mut() {
            trim_scope(scope);
        }
        // Only where it is moved to: a source kept where it cannot sync (from
        // before this was refused) can still be paused, renamed or moved.
        if let Some(locality) = update.locality {
            syncs_at(source.provider, locality)?;
        }
        if let Some(credential) = &credential {
            seal_source(&self.keys, &source.id, Some(credential.as_str()), self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the source's key could not be kept: {error}") })?;
            update.has_credential = Some(true);
        }
        update.credential = None;
        drop(credential);
        // Read only follows the direction at once on every item it synced.
        let direction = update.direction;
        let applied = self.apply_now(Envelope::new(envelope.id.clone(), envelope.actor.clone(), Command::VaultSourceUpdate(update))).await?;
        if direction.is_some() {
            let _held = Running::wait(&source.id).await?;
            // As it is once any run of it ended, which may have found its
            // vault read alone.
            let source = self.vault_source(&source.id).await?;
            for (name, mut prov) in self.keys.synced_items(&source.id) {
                prov.read_only = source.direction == SyncDirection::PullOnly || reads_alone(&source);
                let _ = self.keys.set_provenance(&name, &prov);
            }
            self.let_stale_writebacks_go(&source).await;
        }
        Ok(applied)
    }

    async fn vault_source_delete(&self, envelope: Envelope, delete: v::VaultSourceDelete, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let source = self.vault_source(&delete.id).await?;
        // Never beside a run of it: one in flight would put its items back.
        let _held = Running::wait(&source.id).await?;
        // Which items keep a value here is told by opening each: one still
        // locked (the password set, or its vault's key changed, since this
        // began) lets nothing go. Told once, before any goes: a key changed
        // in the middle is never taken for an item with a value of its own.
        let mut kept = Vec::new();
        if delete.keep_items {
            for (name, _) in self.keys.synced_items(&source.id) {
                let found = self.keys.secret_for_upkeep(&name, key);
                if found.as_ref().is_err_and(|why| is_vault_locked_err(why)) {
                    return Err(Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
                }
                kept.push((name, found.ok().flatten().is_some_and(|text| crate::vault::is_jit(&text))));
            }
        }
        let mut dropped = 0u32;
        if !delete.keep_items {
            for (name, _) in self.keys.synced_items(&source.id) {
                if self.keys.drop_secret(&name).map_err(|error| Rejected::Failed { error })? {
                    dropped += 1;
                    self.clear_policy_of(&envelope.actor, &envelope.id, &name).await;
                }
            }
        } else {
            // Kept, they are the owner's own now: no source, never synced,
            // read only no more. An item whose value was never kept here (a
            // live-fetch source's) has nothing to keep and goes.
            for (name, jit) in kept {
                if jit {
                    if self.keys.drop_secret(&name).unwrap_or(false) {
                        dropped += 1;
                        self.clear_policy_of(&envelope.actor, &envelope.id, &name).await;
                    }
                    continue;
                }
                let _ = self.keys.set_provenance(&name, &Provenance { source_id: String::new(), ..Default::default() });
            }
        }
        let _ = self.keys.drop_writebacks(&source.id);
        failed_runs().remove(&source.id);
        let _ = self.keys.drop_secret(&v::source_secret_name(&source.id));
        let mut applied = self.apply_now(envelope).await?;
        if let Output::VaultSourceDeleted { items_dropped, .. } = &mut applied.output {
            *items_dropped = dropped;
        }
        eprintln!("pill-hub: the owner disconnected password manager source `{}` ({dropped} item(s) let go)", source.id);
        Ok(applied)
    }

    /// A policy let go with its item, as the owner (best effort).
    async fn clear_policy_of(&self, actor: &Actor, id: &str, name: &str) {
        let clear = Envelope::new(format!("{id}:policy:{name}"), actor.clone(), Command::SecretSetPolicy(v::VaultPolicy { secret: name.to_owned(), clear: true, ..Default::default() }));
        if let Err(err) = self.apply_now(clear).await {
            eprintln!("pill-hub: `{name}` was let go, but its vault policy was not: {err:?}");
        }
    }

    async fn vault_source_sync(&self, sync: v::VaultSourceSync, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let source = self.vault_source(&sync.id).await?;
        if let Some(why) = self.withheld_reason(source.provider) {
            return Err(Rejected::invalid(why));
        }
        let report = self.run_source(&source, sync.mode, Asked::Owner { allow_mass: sync.allow_mass }, key).await;
        let r = &report.reconciled;
        Ok(self.vault_sync_done(Output::VaultSynced {
            id: source.id,
            pulled: r.pulled,
            changed: r.added + r.changed + r.restored,
            conflicts: r.conflicts + report.push_conflicts,
            tombstoned: r.tombstoned,
            pushed: report.pushed,
            failed: report.failed,
            error: report.error,
        }))
    }

    async fn vault_conflict_resolve(&self, resolve: v::VaultConflictResolve, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let name = resolve.name.trim().to_owned();
        let prov = self.keys.provenance(&name).filter(|prov| !prov.source_id.is_empty()).ok_or_else(|| Rejected::invalid(format!("`{name}` is no synced item")))?;
        let source = self.vault_source(&prov.source_id).await?;
        // What a write-back of it was last refused with, let go with it.
        let mut let_go = None;
        let mode = {
            // Settled under the source's run lock: never beside a sync.
            let _held = Running::wait(&source.id).await?;
            let prov = self.keys.provenance(&name).unwrap_or(prov);
            // A write-back given up on is let go the same way: upstream's
            // kept, the change made here dropped.
            let failed = prov.sync_state == SyncState::Failed && resolve.resolution == v::ConflictResolution::KeepUpstream;
            if prov.sync_state != SyncState::Conflict && !failed {
                return Err(Rejected::invalid(format!("`{name}` is in no conflict")));
            }
            // Upstream deleted it while it was edited here.
            let gone_upstream = prov.external_hash.is_none();
            match resolve.resolution {
                v::ConflictResolution::KeepUpstream if gone_upstream => {
                    let mut kept = prov.clone();
                    kept.sync_state = SyncState::Tombstoned;
                    kept.tombstoned_at = Some(self.clock.now());
                    let_go = self.keys.writeback_of(&source.id, &name).and_then(|queued| queued.last_error);
                    self.keys.set_provenance(&name, &kept).map_err(|error| Rejected::Failed { error })?;
                    self.keys.writeback_done(&source.id, &name).map_err(|error| Rejected::Failed { error })?;
                    None
                }
                v::ConflictResolution::KeepUpstream => {
                    // The local change goes: the next pull writes upstream's
                    // over it (its base is taken as the local value's).
                    let opened = open_source(&self.keys, &source.id).map_err(Rejected::invalid)?;
                    // Locked by the Vault password, it is taken as changed
                    // from upstream's, whose version is then written over it.
                    let local = match self.keys.secret_for_upkeep(&name, key) {
                        Ok(local) => local,
                        Err(why) if is_vault_locked_err(&why) => None,
                        Err(why) => return Err(Rejected::invalid(why)),
                    };
                    let typed = self.keys.secret_typed(&name).unwrap_or_default();
                    let local_hash = local.as_deref().and_then(|text| item_of(text, &prov.external_id, &typed)).map(|item| vs::item_hash(&opened.salt, &item));
                    let mut kept = prov.clone();
                    kept.synced_hash = local_hash;
                    kept.sync_state = SyncState::Synced;
                    // Deleted here, its delete given up on: there again.
                    kept.tombstoned_at = None;
                    self.keys.set_provenance(&name, &kept).map_err(|error| Rejected::Failed { error })?;
                    self.keys.writeback_done(&source.id, &name).map_err(|error| Rejected::Failed { error })?;
                    Some(v::SyncRunMode::Pull)
                }
                v::ConflictResolution::PushLocal => {
                    if source.direction != SyncDirection::TwoWay {
                        return Err(Rejected::invalid("the source is pull only: nothing is written back to it; keep upstream's"));
                    }
                    if reads_alone(&source) || writes_back_nowhere(source.provider, &source.settings, &source.node_settings) {
                        return Err(Rejected::invalid(format!("{}'s vault, as last synced, is read alone: nothing is written back to it; keep upstream's", source.provider.label())));
                    }
                    // One its manager would refuse is refused now, the
                    // conflict left as it is, never owed only to fail.
                    // Locked, it is not sent either: nothing to ask of it.
                    if let Ok(Some(local)) = self.keys.secret_for_upkeep(&name, key) {
                        let typed = self.keys.secret_typed(&name).unwrap_or_default();
                        if let Some(local) = item_of(&local, &prov.external_id, &typed) {
                            let opened = open_source(&self.keys, &source.id).map_err(Rejected::invalid)?;
                            manager_takes_edit(&source, &name, &prov, &opened.salt, &local, &local)?;
                        }
                    }
                    // Written over upstream's revision as last seen (noted
                    // when the conflict was found); one deleted upstream is
                    // made again.
                    let mut kept = prov.clone();
                    kept.sync_state = SyncState::Pending;
                    if gone_upstream {
                        kept.field_hashes = None;
                    }
                    self.keys.set_provenance(&name, &kept).map_err(|error| Rejected::Failed { error })?;
                    self.keys.queue_writeback(&source.id, &name, "upsert", None, self.clock.now()).map_err(|error| Rejected::Failed { error })?;
                    Some(v::SyncRunMode::Push)
                }
            }
        };
        if let Some(mode) = mode {
            self.run_source(&source, mode, Asked::Owner { allow_mass: false }, key).await;
        } else {
            // No run follows to tell the source's error anew.
            let unwritten = failed_writeback_code(&self.keys, &source.id);
            self.note_status(&source, |status| {
                if let_go.is_some() && status.last_error_code == let_go {
                    told_or_cleared(status, unwritten, self.clock.now());
                }
            })
            .await;
        }
        Ok(self.vault_sync_done(Output::VaultConflictResolved { name, resolution: resolve.resolution }))
    }

    /// A local change of a synced login (`secret.save` with `replace` on its
    /// name): kept, and owed to its two-way source as a write-back.
    /// `key`: the vault's, of the screen that saves it.
    pub(crate) async fn vault_synced_save(&self, save: v::SecretSave, value: Zeroizing<String>, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let name = save.name.trim().to_owned();
        let prov = self.keys.provenance(&name).filter(|prov| !prov.source_id.is_empty()).ok_or_else(|| Rejected::invalid(format!("`{name}` is in a password manager's namespace: its items are kept by their source's sync")))?;
        let source = self.vault_source(&prov.source_id).await?;
        if prov.read_only || source.direction != SyncDirection::TwoWay {
            return Err(Rejected::invalid(format!("`{name}` is synced pull only from {}: change it there", source.provider.label())));
        }
        if source.mode == SyncMode::JitMetadata {
            return Err(Rejected::invalid(format!("`{name}` is fetched live from {}: change it there", source.provider.label())));
        }
        if !save.replace {
            return Err(Rejected::invalid(format!("`{name}` is kept already: say `replace` to change it")));
        }
        let typed = self.keys.secret_typed(&name).unwrap_or_default();
        if typed.kind != SecretKind::Password || save.kind != SecretKind::Password {
            return Err(Rejected::invalid("only a synced login is changed here"));
        }
        // A change its manager would refuse is refused now, never kept here
        // to diverge from upstream (VS-1R3 N2, N5): a mode that only reads, or
        // a manager that never changes an existing item.
        self.manager_takes_change(&source, &name, prov.external_hash.is_some())?;
        let mut parsed = crate::vault::parse(SecretKind::Password, &value, save.label.as_deref(), &[]).map_err(Rejected::invalid)?;
        drop(value);
        // Never beside a run of the source: its push would let this go, and
        // its pull would change what is kept under us.
        let _held = Running::wait(&source.id).await?;
        let prov = self.keys.provenance(&name).unwrap_or(prov);
        if prov.tombstoned() {
            return Err(Rejected::invalid(format!("`{name}` was deleted upstream: it is changed no more")));
        }
        // The source as that run left it: it may have found its vault read
        // alone, or the owner may have set it up anew meanwhile.
        let source = self.vault_source(&source.id).await?;
        if prov.read_only || source.direction != SyncDirection::TwoWay {
            return Err(Rejected::invalid(format!("`{name}` is synced pull only from {}: change it there", source.provider.label())));
        }
        self.manager_takes_change(&source, &name, prov.external_hash.is_some())?;
        // Its label left out: the one kept now, read under the lock, so a
        // rename a pull just took is never written back over (VS-1R3).
        if parsed.typed.label.is_none() {
            parsed.typed.label = self.keys.secret_typed(&name).and_then(|typed| typed.label);
        }
        // Its notes and TOTP key are never shown to the owner's client: left
        // out (or blank), the kept ones stay, and are owed upstream as
        // unchanged (VS-1R2). Read under the lock, so a pull's newer ones are
        // the ones kept, never written over upstream with older ones.
        let kept_raw = self.keys.secret_for_upkeep(&name, key).map_err(|error| if is_vault_locked_err(&error) { Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED) } else { Rejected::Failed { error } })?;
        if let Some(kept_raw) = kept_raw.as_deref() {
            if let Some((value, meta)) = login_with_unshown_kept(&parsed.value, kept_raw).map_err(Rejected::invalid)? {
                parsed.value = value;
                parsed.typed.meta = Some(meta);
            }
        }
        let opened = open_source(&self.keys, &source.id).map_err(Rejected::invalid)?;
        let wanted = item_of(&parsed.value, &prov.external_id, &parsed.typed);
        // What it changes is asked too, now that all of it is known: a
        // manager that writes a name and not a password takes the one change
        // and not the other. Not of one gone upstream and not settled yet:
        // nothing of it is sent until the owner says so, which asks then.
        if let Some(wanted) = wanted.as_ref().filter(|_| prov.external_hash.is_some() || prov.sync_state != SyncState::Conflict) {
            let typed = self.keys.secret_typed(&name).unwrap_or_default();
            let before = kept_raw.as_deref().and_then(|text| item_of(text, &prov.external_id, &typed));
            manager_takes_edit(&source, &name, &prov, &opened.salt, before.as_ref().unwrap_or(wanted), wanted)?;
        }
        let payload_hash = wanted.as_ref().map(|item| vs::item_hash(&opened.salt, item));
        let mut kept = prov.clone();
        if kept.sync_state != SyncState::Conflict {
            kept.sync_state = SyncState::Pending;
        }
        let now = self.clock.now();
        let version = self.keys.put_synced_secret(&name, &parsed.value, now, &parsed.typed, &kept).map_err(|error| Rejected::Failed { error })?;
        self.keys.queue_writeback(&source.id, &name, "upsert", payload_hash.as_deref(), now).map_err(|error| Rejected::Failed { error })?;
        drop(_held);
        self.note_status(&source, |_| {}).await;
        eprintln!("pill-hub: the owner changed synced login `{name}`; its write-back is owed");
        Ok(self.vault_sync_done(crate::vault::kept_output(&name, version, &parsed.typed)))
    }

    /// Whether `source`'s manager takes a change made here to `name`: one
    /// that writes back under its settings, to a vault its last pull found
    /// written back ([`reads_alone`]), and (where it is upstream
    /// already, `exists`) changes an item that exists (VS-1R3 N2, N5).
    fn manager_takes_change(&self, source: &VaultSource, name: &str, exists: bool) -> Result<(), Rejected> {
        // The source's own settings suffice here: a two-way source writes
        // back under every pool machine's too (`writes_back_everywhere`,
        // checked whenever its direction or settings change).
        let settings = v::effective_settings(&source.settings, &source.node_settings, None);
        if reads_alone(source) {
            return Err(Rejected::invalid(format!("{}'s vault, as last synced, is read alone: `{name}` is changed there", source.provider.label())));
        }
        let registry = hub_registry();
        let Some(adapter) = registry.get(source.provider) else { return Ok(()) };
        if !adapter.writes_back(&settings) {
            return Err(Rejected::invalid(format!("{} is read alone as this source is set up: `{name}` is changed there", source.provider.label())));
        }
        if exists {
            if let Err(err) = adapter.edits_existing(&settings) {
                return Err(Rejected::invalid(format!("{} does not take a change to an item it has from here ({}): change `{name}` there", source.provider.label(), err.status_code())));
            }
        }
        Ok(())
    }

    /// A synced item deleted here (`secret.delete`): owed to its two-way
    /// source as a delete (unusable at once), refused on a pull-only one.
    /// None when it is no synced item.
    pub(crate) async fn vault_synced_delete(&self, name: &str) -> Option<Result<Output, Rejected>> {
        let prov = self.keys.provenance(name).filter(|prov| !prov.source_id.is_empty())?;
        let source = match self.vault_source(&prov.source_id).await {
            Ok(source) => source,
            // Its source is gone: it is the owner's own, let go as any.
            Err(_) => return None,
        };
        let refused = |prov: &Provenance, source: &VaultSource| {
            let writes_back = hub_registry().get(source.provider).is_none_or(|adapter| adapter.writes_back(&v::effective_settings(&source.settings, &source.node_settings, None)));
            let pull_only = prov.read_only || source.direction != SyncDirection::TwoWay || reads_alone(source) || !writes_back;
            pull_only.then(|| Some(Err(Rejected::invalid(format!("`{name}` is synced pull only from {}: delete it there, or narrow the source's scope", source.provider.label())))))
        };
        if let Some(refused) = refused(&prov, &source) {
            return refused;
        }
        let held = match Running::wait(&source.id).await {
            Ok(held) => held,
            Err(refused) => return Some(Err(refused)),
        };
        // The source as the run before left it, or the owner meanwhile
        // (`vault_synced_save`).
        let source = match self.vault_source(&source.id).await {
            Ok(source) => source,
            Err(_) => return None,
        };
        let now = self.clock.now();
        let mut kept = self.keys.provenance(name).unwrap_or(prov);
        if let Some(refused) = refused(&kept, &source) {
            return refused;
        }
        kept.sync_state = SyncState::Pending;
        kept.tombstoned_at = Some(now);
        if let Err(error) = self.keys.set_provenance(name, &kept).and_then(|_| self.keys.queue_writeback(&source.id, name, "delete", None, now)) {
            return Some(Err(Rejected::Failed { error }));
        }
        drop(held);
        self.note_status(&source, |_| {}).await;
        Some(Ok(Output::SecretDeleted { name: name.to_owned(), gone: true }))
    }

    // ----------------------------------------------------------- running

    /// Pulls a source (and pushes its write-backs), wherever it syncs. A
    /// source already running is left to that run. `key`: the vault's, of
    /// the owner's own unlocked screen that asked, which alone opens what a
    /// Vault password locks; a scheduled run has none.
    pub(crate) async fn run_source(&self, source: &VaultSource, mode: v::SyncRunMode, by: Asked, key: Option<&VaultSecretKey>) -> RunReport {
        let (asked, allow_mass) = match by {
            Asked::Schedule => (false, false),
            Asked::Owner { allow_mass } => (true, allow_mass),
        };
        let mut report = RunReport::default();
        if (source.paused || source.status.halted) && !asked {
            return report;
        }
        // Whoever asks (a conflict's settling runs its source too).
        if self.withheld(source.provider) {
            report.error = Some("provider_unavailable".into());
            return report;
        }
        // Before its credential is opened, or any write-back is tried: what
        // it owes is kept, no try of it spent, for when the owner moves it.
        if misplaced(source.provider, source.locality) {
            report.error = Some(LOCALITY_MISMATCH.into());
            self.note_misplaced(source).await;
            return report;
        }
        let Some(_held) = Running::take(&source.id) else {
            report.error = Some("already_running".into());
            return report;
        };
        let opened = match open_source(&self.keys, &source.id) {
            Ok(opened) => opened,
            Err(_) => {
                report.error = Some("source_key_missing".into());
                self.note_error(source, "source_key_missing").await;
                return report;
            }
        };
        let now = self.clock.now();
        let pulls = matches!(mode, v::SyncRunMode::Pull | v::SyncRunMode::Both);
        // Never to a manager that writes nothing back, whose node may be an
        // older one that would still try.
        let writes_back = !writes_back_nowhere(source.provider, &source.settings, &source.node_settings);
        if !writes_back {
            self.let_stale_writebacks_go(source).await;
        }
        let pushes = matches!(mode, v::SyncRunMode::Push | v::SyncRunMode::Both) && source.direction == SyncDirection::TwoWay && writes_back;
        let mut ran_on: Option<Ran> = None;
        if pulls {
            match self.pull_items(source, &opened).await {
                Ok(pulled) => {
                    ran_on = Some(pulled.ran.clone());
                    if pulled.truncated {
                        eprintln!("pill-hub: source `{}`'s pull was cut to its bound: nothing missing is taken as deleted", source.id);
                    }
                    match reconcile(&self.keys, source, &PulledItems { salt: &opened.salt, items: &pulled.items, complete: pulled.complete, writeback: pulled.writeback, vaults_listed: pulled.vaults_listed.as_ref() }, allow_mass, key, now) {
                        Ok(done) => {
                            for name in &done.pruned {
                                self.clear_policy_as_owner(name).await;
                            }
                            let (guarded, missing_vault) = (done.guarded, done.missing_vault);
                            report.reconciled = done;
                            let node = match pulled.ran {
                                Ran::Node(node) => Some(node),
                                Ran::Hub => None,
                            };
                            let writeback = pulled.writeback;
                            // The pull ran, but a write-back given up on
                            // still says why.
                            let unwritten = failed_writeback_code(&self.keys, &source.id);
                            self.note_status(source, |status| {
                                status.last_pull_at = Some(now);
                                status.next_pull_at = source.schedule.next_after(Some(now), now);
                                status.pull_behind_since = None;
                                status.missed_pulls = 0;
                                status.due_when_online = false;
                                status.consecutive_failures = 0;
                                // Nothing mends a lost vault but the owner.
                                status.halted = missing_vault;
                                if missing_vault {
                                    status.last_error_code = Some(SHARE_NOT_FOUND.into());
                                    status.last_error_at = Some(now);
                                } else if guarded {
                                    status.last_error_code = Some("mass_tombstone_guard".into());
                                    status.last_error_at = Some(now);
                                } else {
                                    told_or_cleared(status, unwritten, now);
                                }
                                status.active_node = node;
                                status.supports_writeback = writeback;
                            })
                            .await;
                            if missing_vault {
                                // Nor is anything written back this run.
                                report.error = Some(SHARE_NOT_FOUND.into());
                            } else if guarded {
                                report.error = Some("mass_tombstone_guard".into());
                            }
                        }
                        Err(error) => {
                            eprintln!("pill-hub: source `{}`'s pull could not be kept: {error}", source.id);
                            report.error = Some("store_failed".into());
                            self.note_error(source, "store_failed").await;
                        }
                    }
                }
                Err(refused) => {
                    report.error = Some(refused.status_code());
                    if refused.0 == "machine_away" {
                        self.note_behind(source, now).await;
                    } else {
                        // Its fixed detail told; one only the owner can mend
                        // (a mode this machine cannot run) halts it rather
                        // than being tried again forever (VS-1R3 X4).
                        self.note_refused(source, &refused).await;
                    }
                }
            }
        }
        if pushes && report.error.as_deref().is_none_or(|code| code == "mass_tombstone_guard") {
            self.push_writebacks(source, &Pushing { opened: &opened, ran: ran_on, asked, key }, &mut report).await;
        }
        report
    }

    /// A source's items, read where it syncs.
    async fn pull_items(&self, source: &VaultSource, opened: &Opened) -> Result<Pulled, NotRun> {
        match source.locality {
            SyncLocality::Hub => {
                let registry = hub_registry();
                let req = vs::PullRequest {
                    source_id: source.id.clone(),
                    scope: source.scope.clone(),
                    mode: source.mode,
                    since: None,
                    secrets: opened.secrets(),
                    settings: v::effective_settings(&source.settings, &source.node_settings, None),
                };
                match tokio::time::timeout(hub_adapter_wait(), registry.pull(SyncLocality::Hub, source.provider, &req)).await {
                    Ok(Ok(batch)) => {
                        let writeback = batch.supports_writeback.unwrap_or_else(|| registry.writes_back(source.provider, &req.settings));
                        Ok(Pulled { complete: batch.complete && !batch.truncated, truncated: batch.truncated, items: batch.items, writeback, vaults_listed: batch.vaults_listed, ran: Ran::Hub })
                    }
                    Ok(Err(err)) => Err(NotRun::of(err)),
                    Err(_) => Err(NotRun::new("timed_out")),
                }
            }
            SyncLocality::MachinePool => {
                // Before its credential leaves the hub.
                if !runs_at(source.provider, SyncLocality::MachinePool) {
                    return Err(NotRun::new("provider_unavailable"));
                }
                let files = self.files.get().ok_or(NotRun::new("machine_away"))?;
                let pool = self.pool_online(source).await.map_err(|_| NotRun::new("store_failed"))?;
                // The first machine that answers. A pull reads alone, so one
                // whose line went away is passed over for the next; one that
                // took it and did not answer in time is not (it may still
                // be reading), nor sent it again until the next try.
                for node in pool {
                    let order = pill_proto::wire::VaultSyncPull {
                        id: String::new(),
                        source: source.id.clone(),
                        provider: source.provider,
                        scope: source.scope.clone(),
                        mode: source.mode,
                        since: None,
                        salt: opened.salt_hex.to_string(),
                        credential: opened.credential.as_ref().map(|c| c.to_string()),
                        settings: v::effective_settings(&source.settings, &source.node_settings, Some(&node)),
                    };
                    match files.vault_sync_pull(&node, order).await {
                        Ok(mut batch) if batch.ok => {
                            // Held to the same bounds here as on the node.
                            let held = vs::bounded_for(vs::PullBatch { items: std::mem::take(&mut batch.items), complete: batch.complete, truncated: batch.truncated, supports_writeback: Some(batch.supports_writeback), vaults_listed: None }, source.mode);
                            return Ok(Pulled { complete: held.complete && !held.truncated, truncated: held.truncated, items: held.items, writeback: batch.supports_writeback, vaults_listed: held.vaults_listed, ran: Ran::Node(node) });
                        }
                        Ok(batch) => return Err(NotRun::said(batch.error.as_deref(), batch.detail.as_deref())),
                        Err(error) if error == crate::files::MACHINE_WENT_AWAY => continue,
                        Err(_) => return Err(NotRun::new("timed_out")),
                    }
                }
                Err(NotRun::new("machine_away"))
            }
        }
    }

    /// Write-backs sent where the source syncs, at most [`batch_most`] of
    /// them: an answer for each one tried, in order, the rest never tried;
    /// and why none was, where its manager could not be opened at all.
    async fn push_some(&self, source: &VaultSource, opened: &Opened, ran: &Option<Ran>, pushes: Vec<Push>) -> (Vec<Result<vs::PushOutcome, NotRun>>, Option<NotRun>) {
        if source.locality == SyncLocality::MachinePool {
            let mut done = Vec::with_capacity(pushes.len());
            for push in pushes {
                done.push(self.push_to_machine(source, opened, ran, push).await);
            }
            return (done, None);
        }
        let settings = v::effective_settings(&source.settings, &source.node_settings, None);
        let reqs: Vec<vs::PushRequest> = pushes
            .into_iter()
            .map(|push| vs::PushRequest { source_id: source.id.clone(), op: push.op, item: push.item, base_revision: push.base, changed: push.changed, secrets: opened.secrets(), settings: settings.clone() })
            .collect();
        let time = BatchTime::of(hub_adapter_wait(), reqs.len());
        let now = tokio::time::Instant::now();
        // Kept here, so what was written before a batch is cut off is known.
        let answers = vs::PushAnswers::within(now + time.start, now + time.item);
        let ended = tokio::time::timeout(time.whole, hub_registry().push_batch(SyncLocality::Hub, source.provider, &reqs, &answers)).await;
        let mut done: Vec<_> = answers.take().into_iter().map(|one| one.map_err(NotRun::of)).collect();
        match ended {
            Ok(Ok(())) => (done, None),
            Ok(Err(err)) => (done, Some(NotRun::of(err))),
            Err(_) => {
                // The one it hung on; none where every item was answered.
                if done.len() < reqs.len() {
                    done.push(Err(NotRun::new("timed_out")));
                }
                (done, None)
            }
        }
    }

    /// One write-back sent to one machine of the source's pool alone (the
    /// pull's first), never sent again elsewhere once it was handed over,
    /// whatever came of it.
    async fn push_to_machine(&self, source: &VaultSource, opened: &Opened, ran: &Option<Ran>, push: Push) -> Result<vs::PushOutcome, NotRun> {
        // Before its credential leaves the hub.
        if !runs_at(source.provider, SyncLocality::MachinePool) {
            return Err(NotRun::new("provider_unavailable"));
        }
        let files = self.files.get().ok_or(NotRun::new("machine_away"))?;
        let mut pool = self.pool_online(source).await.map_err(|_| NotRun::new("store_failed"))?;
        if let Some(Ran::Node(node)) = ran {
            if let Some(at) = pool.iter().position(|n| n == node) {
                let first = pool.remove(at);
                pool.insert(0, first);
            }
        }
        let Some(node) = pool.into_iter().next() else { return Err(NotRun::new("machine_away")) };
        let order = pill_proto::wire::VaultSyncPush {
            id: String::new(),
            source: source.id.clone(),
            provider: source.provider,
            op: push.op,
            item: push.item,
            base_revision: push.base,
            changed: push.changed.into_iter().collect(),
            salt: opened.salt_hex.to_string(),
            credential: opened.credential.as_ref().map(|c| c.to_string()),
            settings: v::effective_settings(&source.settings, &source.node_settings, Some(&node)),
        };
        match files.vault_sync_push(&node, order).await {
            Ok(pushed) if pushed.ok => pushed.result.map(vs::PushOutcome::from).ok_or(NotRun::new("provider_error")),
            Ok(pushed) => Err(NotRun::said(pushed.error.as_deref(), pushed.detail.as_deref())),
            Err(error) if error == crate::files::MACHINE_WENT_AWAY => Err(NotRun::new("machine_away")),
            Err(_) => Err(NotRun::new("timed_out")),
        }
    }

    /// What a source owes a manager that writes nothing back any more, let go:
    /// each item upstream's again at the next pull, which writes its version
    /// over the change made here, and read only. One in conflict stays the
    /// owner's to settle, and so does an edit of one gone upstream: there is
    /// no version there to take, and the next pull would let it go. Under the source's run, which the caller holds.
    async fn let_stale_writebacks_go(&self, source: &VaultSource) {
        // As it is kept now: set up anew since it was read, what it owes may
        // be written back after all.
        let Ok(source) = self.vault_source(&source.id).await else { return };
        if !writes_back_nowhere(source.provider, &source.settings, &source.node_settings) {
            return;
        }
        let told = told_by_writebacks(&self.keys, &source.id);
        let mut let_go = false;
        for (name, mut prov) in self.keys.synced_items(&source.id) {
            if !matches!(prov.sync_state, SyncState::Pending | SyncState::Failed) {
                continue;
            }
            let deletes = self.keys.writeback_of(&source.id, &name).is_some_and(|queued| queued.op == "delete");
            prov.read_only = true;
            prov.tombstoned_at = None;
            if prov.external_hash.is_none() && !deletes {
                prov.sync_state = SyncState::Conflict;
            } else {
                prov.sync_state = SyncState::Synced;
                // The value kept here is not upstream's: taken as changed
                // there, so the pull is never read as finding it unchanged.
                prov.synced_hash = None;
            }
            if self.keys.set_provenance(&name, &prov).is_ok() {
                let _ = self.keys.writeback_done(&source.id, &name);
                let_go = true;
            }
        }
        if let_go {
            failed_runs().remove(&source.id);
            let now = self.clock.now();
            self.note_status(&source, |status| {
                if writeback_told(status, &told) {
                    told_or_cleared(status, None, now);
                }
            })
            .await;
        }
    }

    /// A write-back owed, made ready to send: none for one left as it is (in
    /// conflict, locked by the Vault password, failed past its tries and not
    /// `asked` for) or with nothing to send any more.
    fn ready_writeback(&self, source: &VaultSource, pushing: &Pushing<'_>, queued: QueuedWriteback) -> Option<(Owed, Push)> {
        let Pushing { opened, asked, key, .. } = pushing;
        let Some(prov) = self.keys.provenance(&queued.name) else {
            let _ = self.keys.writeback_done(&source.id, &queued.name);
            return None;
        };
        if prov.sync_state == SyncState::Conflict {
            return None;
        }
        // Failed past its tries: kept owed, tried again on the owner's
        // own sync alone.
        if queued.attempts >= WRITEBACK_TRIES_MOST && !*asked {
            return None;
        }
        let op = if queued.op == "delete" { WritebackOp::Delete } else { WritebackOp::Upsert };
        let typed = self.keys.secret_typed(&queued.name).unwrap_or_default();
        let item = match op {
            WritebackOp::Delete => ExternalItem::new(prov.external_id.clone(), typed.label.clone().unwrap_or_default()).with(|i| i.kind = typed.kind),
            WritebackOp::Upsert => {
                let local = match self.keys.secret_for_upkeep(&queued.name, *key) {
                    Ok(local) => local,
                    // Locked by the Vault password: still owed, no try
                    // counted, sent when the owner syncs it from Settings
                    // unlocked.
                    Err(why) if is_vault_locked_err(&why) => return None,
                    Err(_) => None,
                };
                match local.as_deref().and_then(|text| item_of(text, &prov.external_id, &typed)) {
                    Some(item) => item,
                    None => {
                        let _ = self.keys.writeback_done(&source.id, &queued.name);
                        return None;
                    }
                }
            }
        };
        // Named in its manager's vault, as its last pull said (VS-1R3 X3):
        // never part of its fingerprint.
        let item = item.with(|i| i.vault = prov.vault.clone());
        let local_hash = vs::item_hash(&opened.salt, &item);
        let local_fields = field_hashes(&opened.salt, &item);
        // Gone upstream and made again (`push_local` on a deleted one):
        // created whole, every field.
        let create = op == WritebackOp::Upsert && prov.external_hash.is_none();
        let push = Push {
            op,
            changed: if create || op == WritebackOp::Delete { v::ItemField::ALL.into_iter().collect() } else { changed_fields(&opened.salt, &item, prov.field_hashes.as_deref()) },
            item: if create { item.with(|i| i.external_id.clear()) } else { item },
            base: if create { None } else { prov.external_hash.clone() },
        };
        Some((Owed { queued, prov, op, local_hash, local_fields }, push))
    }

    /// Sends a source the write-backs it is owed, [`batch_most`] at a time:
    /// those never tried first, then the least tried, each oldest first, so
    /// one its manager refuses every time holds back no other. One that meets
    /// an error the next would too ([`vs::SyncError::stops_batch`]) is the
    /// last this run: the rest stay owed, no try of theirs spent.
    ///
    /// What goes wrong is told on the source and backed off from
    /// ([`push_due`]), but never halts it: its pulls go on, and halt it
    /// themselves where its credential is refused.
    async fn push_writebacks(&self, source: &VaultSource, pushing: &Pushing<'_>, report: &mut RunReport) {
        let now = self.clock.now();
        // Read before any is edited, sent or let go.
        let told = told_by_writebacks(&self.keys, &source.id);
        let mut queue = self.keys.writebacks(&source.id);
        queue.sort_by_key(|queued| queued.attempts);
        let mut queue = queue.into_iter();
        let mut pushed_any = false;
        let mut stopped: Option<String> = None;
        let mut failed_code: Option<String> = None;
        let mut refused_code: Option<String> = None;
        let mut read_only = false;
        let mut sent = false;
        loop {
            // A batch's values are opened together, and no more of them.
            let mut owed = Vec::new();
            let mut pushes = Vec::new();
            while pushes.len() < batch_most(source.locality) {
                let Some(queued) = queue.next() else { break };
                if let Some((one, push)) = self.ready_writeback(source, pushing, queued) {
                    owed.push(one);
                    pushes.push(push);
                }
            }
            if pushes.is_empty() {
                break;
            }
            sent = true;
            let (answers, not_opened) = self.push_some(source, pushing.opened, &pushing.ran, pushes).await;
            // Some never tried: the manager stopped there.
            let short = answers.len() < owed.len();
            if let Some(refused) = not_opened {
                // No item's doing, so none is ever given up on for it. One
                // that is not at its last try counts it all the same: a
                // restart then still knows something failed ([`push_due`]).
                let code = refused.status_code();
                let counts = owed.iter().map(|one| &one.queued).filter(|queued| queued.attempts + 1 < WRITEBACK_TRIES_MOST).max_by_key(|queued| queued.attempts);
                if let Some(queued) = counts {
                    let _ = self.keys.writeback_failed(&source.id, &queued.name, &code);
                }
                report.error = Some(code.clone());
                stopped = Some(code);
            }
            for (one, answer) in owed.into_iter().zip(answers) {
                let Owed { queued, prov, op, local_hash, local_fields } = one;
                // Sent again on the owner's own sync: its tries begin again.
                if queued.attempts >= WRITEBACK_TRIES_MOST {
                    let _ = self.keys.writeback_retry(&source.id, &queued.name);
                }
                match answer {
                    Ok(vs::PushOutcome::Applied { external_id, new_hash, updated_at }) => {
                        pushed_any = true;
                        report.pushed += 1;
                        if op == WritebackOp::Delete {
                            let _ = self.keys.writeback_done(&source.id, &queued.name);
                            if self.keys.drop_secret(&queued.name).unwrap_or(false) {
                                self.clear_policy_as_owner(&queued.name).await;
                            }
                            continue;
                        }
                        // Done only while it is still the edit queued: a newer
                        // one queued meanwhile stays owed, on the new revision.
                        let done = self.keys.writeback_done_if(&source.id, &queued.name, queued.queued_at).unwrap_or(false);
                        let kept = Provenance {
                            source_id: source.id.clone(),
                            external_id,
                            external_hash: Some(new_hash).filter(|hash| !hash.is_empty()).or(Some(local_hash.clone())),
                            synced_hash: Some(local_hash),
                            external_updated_at: updated_at.or(prov.external_updated_at),
                            synced_at: Some(now),
                            read_only: false,
                            sync_state: if done { SyncState::Synced } else { SyncState::Pending },
                            tombstoned_at: None,
                            field_hashes: Some(local_fields),
                            vault: prov.vault.clone(),
                            upstream_meta: None,
                        };
                        let _ = self.keys.set_provenance(&queued.name, &kept);
                    }
                    Ok(vs::PushOutcome::Conflict { upstream }) => {
                        // Never written over: the owner settles it.
                        report.push_conflicts += 1;
                        let mut kept = prov.clone();
                        kept.sync_state = SyncState::Conflict;
                        if !upstream.external_hash.is_empty() {
                            kept.external_hash = Some(upstream.external_hash.clone());
                        }
                        kept.upstream_meta = upstream_meta_of(&upstream);
                        let _ = self.keys.set_provenance(&queued.name, &kept);
                    }
                    Err(NotRun("machine_away", _)) => {
                        // Kept owed; never sent elsewhere now.
                        report.error = Some("machine_away".into());
                        break;
                    }
                    // A delete of what is gone upstream already is done.
                    Err(NotRun("not_found", _)) if op == WritebackOp::Delete => {
                        report.pushed += 1;
                        let _ = self.keys.writeback_done(&source.id, &queued.name);
                        if self.keys.drop_secret(&queued.name).unwrap_or(false) {
                            self.clear_policy_as_owner(&queued.name).await;
                        }
                    }
                    Err(refused) => {
                        let code = refused.status_code();
                        read_only |= refused.1 == Some(vs::SyncError::ReadOnly);
                        // Refused for good (read only, a change the manager
                        // cannot make): failed at once, never tried again
                        // unasked (VS-1R3 X4). Any other is counted, and
                        // backed off from (VS-1R R2-2).
                        refused_code = Some(code.clone());
                        let tries = if refused.permanent() {
                            self.keys.writeback_gave_up(&source.id, &queued.name, &code, WRITEBACK_TRIES_MOST).map(|()| WRITEBACK_TRIES_MOST).unwrap_or(WRITEBACK_TRIES_MOST)
                        } else {
                            self.keys.writeback_failed(&source.id, &queued.name, &code).unwrap_or(WRITEBACK_TRIES_MOST)
                        };
                        if tries >= WRITEBACK_TRIES_MOST {
                            report.failed += 1;
                            failed_code = Some(code.clone());
                            let mut kept = prov.clone();
                            kept.sync_state = SyncState::Failed;
                            let _ = self.keys.set_provenance(&queued.name, &kept);
                        }
                        if refused.stops() {
                            report.error = Some(code.clone());
                            stopped = Some(code);
                        }
                    }
                }
            }
            if short || stopped.is_some() || report.error.as_deref() == Some("machine_away") {
                break;
            }
        }
        if read_only {
            // Told on each item too, so nothing waiting on this run is kept
            // for a vault that takes no change.
            for (name, mut prov) in self.keys.synced_items(&source.id) {
                prov.read_only = true;
                let _ = self.keys.set_provenance(&name, &prov);
            }
        }
        let mended = pushed_any && stopped.is_none();
        let error = stopped.or(failed_code).or(refused_code);
        {
            let mut failed = failed_runs();
            match &error {
                Some(code) => {
                    // One that wrote something is no run in a row with those before.
                    let before = if pushed_any { 0 } else { failed.get(&source.id).map_or(0, |failed| failed.runs) };
                    failed.insert(source.id.clone(), FailedRuns { runs: (before + 1).min(FAILED_RUNS_MOST), code: code.clone() });
                }
                // Its machine being away is no answer of its manager's.
                None if sent && report.error.as_deref() != Some("machine_away") => drop(failed.remove(&source.id)),
                None => {}
            }
        }
        let unwritten = failed_writeback_code(&self.keys, &source.id);
        // As the run ends: a long one's backoff is not over before it is.
        let ended = self.clock.now();
        self.note_status(source, |status| {
            // A vault its pull did not find is no nearer for a write-back to
            // another: the next pull tells.
            let lost_vault = status.halted && status.last_error_code.as_deref() == Some(SHARE_NOT_FOUND);
            if pushed_any {
                status.last_push_at = Some(now);
                if mended && !lost_vault {
                    // What halted it is mended: a write-back went through.
                    status.halted = false;
                }
            }
            if read_only {
                // Until a pull finds it written back again.
                status.supports_writeback = false;
            }
            if let Some(code) = error {
                // Nor is what halted it forgotten for one that would not: the
                // next write-back to go through would lift the halt.
                if !lost_vault || v::error_halts(&code) {
                    told_or_cleared(status, Some(code), ended);
                    // Its backoff runs from this one ([`push_due`]).
                    status.last_error_at = Some(ended);
                }
            } else if pushed_any && !lost_vault && writeback_told(status, &told) {
                // Over once one goes through with none left failed (VS-1R M4).
                told_or_cleared(status, unwritten, ended);
            }
        })
        .await;
    }

    // ----------------------------------------------------------- status

    /// Writes a source's status: `change` applied to the one kept, and its
    /// counts read again from `keys.db`.
    pub(crate) async fn note_status(&self, source: &VaultSource, change: impl FnOnce(&mut VaultSourceStatus)) {
        self.note_kept(&source.id, |_, status| {
            change(status);
            true
        })
        .await;
    }

    /// [`Self::note_status`], `change` also given the source as it is kept,
    /// the one reading of it there is: `false` writes nothing.
    async fn note_kept(&self, id: &str, change: impl FnOnce(&VaultSource, &mut VaultSourceStatus) -> bool) {
        let Ok(kept) = self.vault_source(id).await else { return };
        let mut status = kept.status.clone();
        if !change(&kept, &mut status) {
            return;
        }
        let (items, conflicts, pending, failed) = counts(&self.keys, id);
        status.item_count = items;
        status.conflict_count = conflicts;
        status.pending_writebacks = pending;
        status.failed_writebacks = failed;
        if status == kept.status {
            return;
        }
        // A halt for where the source syncs holds only while it syncs there:
        // the record drops it if the owner moved the source since `kept` was
        // read, as his move is what lifts it.
        let halts_here = status.halted && status.last_error_code.as_deref() == Some(LOCALITY_MISMATCH);
        let if_locality = halts_here.then_some(kept.locality);
        // Each write its own id: two in one millisecond are never taken for
        // one replayed.
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let write = format!("vault-status:{id}:{}:{n}:{}", self.clock.now(), crate::keys::random_hex(4).unwrap_or_default());
        if let Err(err) = self.record.hub(write, Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.to_owned(), status, if_locality })).await {
            eprintln!("pill-hub: source `{id}`'s status was not kept: {err:?}");
        }
    }

    /// A run that failed: its error's code noted, its failures counted, and
    /// its next try put off by [`v::retry_backoff_ms`]; an error only the
    /// owner can mend halts it until he changes the source or syncs it.
    async fn note_error(&self, source: &VaultSource, code: &str) {
        self.note_error_halting(source, code, v::error_halts(code)).await;
    }

    async fn note_error_halting(&self, source: &VaultSource, code: &str, halts: bool) {
        let now = self.clock.now();
        self.note_status(source, |status| failed(status, source, code, halts, now)).await;
    }

    /// Halts a source kept where its provider does not run, unless the owner
    /// has moved it since `source` was read: a tick reads every source, then
    /// runs them in turn, and an older reading never undoes that move. Judged
    /// on the reading its status is written over, not on one before it; a
    /// move after that reading is the record's to see ([`Self::note_kept`]).
    async fn note_misplaced(&self, source: &VaultSource) {
        let now = self.clock.now();
        self.note_kept(&source.id, |kept, status| {
            let still = misplaced(kept.provider, kept.locality);
            if still {
                failed(status, kept, LOCALITY_MISMATCH, true, now);
            }
            still
        })
        .await;
    }

    /// A run a manager (or the hub) refused: [`Self::note_error`] with its
    /// fixed detail, halted as well when trying again cannot change it.
    async fn note_refused(&self, source: &VaultSource, refused: &NotRun) {
        self.note_error_halting(source, &refused.status_code(), refused.permanent() || v::error_halts(refused.0)).await;
    }

    /// A due pull no machine of the pool could run: owed the moment one
    /// comes back, each slot missed meanwhile counted.
    async fn note_behind(&self, source: &VaultSource, now: Millis) {
        self.note_status(source, |status| {
            if !status.due_when_online {
                status.due_when_online = true;
                status.pull_behind_since = Some(status.next_pull_at.unwrap_or(now).min(now));
                status.missed_pulls = status.missed_pulls.saturating_add(1);
            }
            // Its machines being away is no failure of its own: a backoff
            // left from before never holds back the pull owed on their
            // return (VS-1R R2-3).
            status.consecutive_failures = 0;
            status.last_error_code = Some("machine_away".into());
            status.last_error_at = Some(now);
            status.next_pull_at = source.schedule.next_after(Some(now), now);
        })
        .await;
    }

    /// A policy let go with an item pruned in the background, as the
    /// workspace's owner (best effort).
    async fn clear_policy_as_owner(&self, name: &str) {
        let owner = self.record.read(|store| Ok(store.all::<Member>()?.into_iter().filter(|m| m.role == MemberRole::Owner && !m.revoked).map(|m| m.id).min_by(|a, b| a.as_str().cmp(b.as_str())))).await;
        if let Ok(Some(owner)) = owner {
            self.clear_policy_of(&Actor::Member { member: owner }, &format!("vault-prune:{}:{}", self.clock.now(), crate::keys::random_hex(4).unwrap_or_default()), name).await;
        }
    }

    /// The scheduler's tick: each source due (its pull's time come, owed
    /// since its machines were away and one is back, or write-backs owed)
    /// runs once; one due whose machines are all away waits, counted. A
    /// halted source waits for the owner; a failing one for its backoff.
    pub async fn vault_sync_tick(&self) {
        let Ok(sources) = self.vault_sources().await else { return };
        let now = self.clock.now();
        for source in sources {
            if source.paused || source.status.halted || self.withheld(source.provider) {
                continue;
            }
            let due_pull = pull_due(&source.status, now);
            // An edit the Vault password locks waits for the owner to sync
            // it from Settings unlocked: no schedule opens it.
            let readable = |queued: &&QueuedWriteback| queued.op == "delete" || !self.keys.vault_sealed(&queued.name);
            // One in conflict waits for him to settle it.
            let settled = |queued: &&QueuedWriteback| self.keys.provenance(&queued.name).is_none_or(|prov| prov.sync_state != SyncState::Conflict);
            let owed: Vec<(u32, Millis)> = self.keys.writebacks(&source.id).iter().filter(|queued| queued.attempts < WRITEBACK_TRIES_MOST).filter(readable).filter(settled).map(|queued| (queued.attempts, queued.queued_at)).collect();
            let owed_push = source.direction == SyncDirection::TwoWay && push_due(&source.status, &owed, failed_runs_of(&source.id), now);
            if !due_pull && !owed_push {
                continue;
            }
            // One no machine of any pool can run waits for none of them:
            // `run_source` refuses it for what it is.
            if source.locality == SyncLocality::MachinePool && !misplaced(source.provider, source.locality) {
                let online = self.pool_online(&source).await.unwrap_or_default();
                if online.is_empty() {
                    if due_pull {
                        if source.status.due_when_online {
                            // Still away: a slot that passed is one more missed.
                            if source.status.next_pull_at.is_some_and(|at| at <= now) {
                                self.note_status(&source, |status| {
                                    status.missed_pulls = status.missed_pulls.saturating_add(1);
                                    status.next_pull_at = source.schedule.next_after(Some(now), now);
                                })
                                .await;
                            }
                        } else {
                            self.note_behind(&source, now).await;
                        }
                    }
                    continue;
                }
            }
            let mode = match (due_pull, owed_push) {
                (true, true) => v::SyncRunMode::Both,
                (true, false) => v::SyncRunMode::Pull,
                _ => v::SyncRunMode::Push,
            };
            let report = self.run_source(&source, mode, Asked::Schedule, None).await;
            if let Some(error) = report.error {
                eprintln!("pill-hub: source `{}` did not sync: {error}", source.id);
            }
        }
    }
}

/// A url no item has: what stands for one upstream may have, and is not known
/// to ([`manager_takes_edit`]).
const SOME_URL_THERE: &str = "https://not-known.invalid/";

/// Upstream's urls, as well as they are known, where `wanted`'s are not as last
/// synced (`synced`). In conflict, what its last pull saw there. Else what the
/// item had at its last sync: `before`'s, unless they were changed here since,
/// and then those of `wanted` that were. None: not known, or one is not in
/// `wanted`.
fn urls_upstream(prov: &Provenance, salt: &[u8], synced: &str, before: &ExternalItem, wanted: &ExternalItem) -> Option<Vec<String>> {
    if prov.sync_state == SyncState::Conflict {
        let seen: serde_json::Value = serde_json::from_str(prov.upstream_meta.as_deref()?).ok()?;
        return serde_json::from_value(seen.get("urls")?.clone()).ok();
    }
    if !changed_fields(salt, before, Some(synced)).contains(&v::ItemField::Urls) {
        return Some(before.urls.clone());
    }
    urls_as_synced(salt, &wanted.urls, synced)
}

/// Whether `source`'s manager takes `wanted` in place of `before`, the item
/// as kept here until now ([`vs::VaultSyncAdapter::check_writeback_edit`]);
/// one gone upstream, as a new item. Asked before it is kept or owed.
fn manager_takes_edit(source: &VaultSource, name: &str, prov: &Provenance, salt: &[u8], before: &ExternalItem, wanted: &ExternalItem) -> Result<(), Rejected> {
    let registry = hub_registry();
    let Some(adapter) = registry.get(source.provider) else { return Ok(()) };
    let settings = v::effective_settings(&source.settings, &source.node_settings, None);
    let taken = if prov.external_hash.is_none() {
        adapter.check_writeback_create(&settings, wanted)
    } else {
        // As last synced, where that was noted; else as kept until now.
        let synced = prov.field_hashes.clone().unwrap_or_else(|| field_hashes(salt, before));
        let changed = changed_fields(salt, wanted, Some(&synced));
        let mut there = before.clone();
        let mut known = true;
        if changed.contains(&v::ItemField::Urls) {
            let urls = urls_upstream(prov, salt, &synced, before, wanted);
            known = urls.is_some();
            there.urls = urls.unwrap_or_default();
        }
        adapter.check_writeback_edit(&settings, &there, wanted, &changed).and_then(|()| {
            if known {
                return Ok(());
            }
            // Asked as if one of upstream's were let go: a manager that takes
            // that takes any, one that does not is never sent a guess.
            there.urls = vec![SOME_URL_THERE.to_owned()];
            adapter.check_writeback_edit(&settings, &there, wanted, &changed)
        })
    };
    taken.map_err(|err| {
        let (code, manager) = (err.status_code(), source.provider.label());
        Rejected::invalid(match code.as_str() {
            vs::providers::proton_pass::SECRET_UPDATE_REFUSED => format!("{manager} takes no change to a username, password, one-time code or note from here ({code}): change `{name}` there"),
            vs::providers::proton_pass::URL_REMOVAL_REFUSED => format!("{manager} takes new websites from here but removes none ({code}): change `{name}` there"),
            "url_with_comma" => format!("{manager} takes no website with a comma in it from here ({code}): add it to `{name}` there"),
            vs::providers::proton_pass::NOTES_REFUSED => format!("{manager} takes no new login with a note from here ({code}): make `{name}` again there, or keep upstream's"),
            _ => format!("{manager} does not take this change to `{name}` from here ({code}): make it there"),
        })
    })
}

/// Who a run is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Schedule,
    /// The owner's own `Sync now` (a paused or halted source still runs, a
    /// failed write-back is tried again). `allow_mass`: he said it lifts the
    /// mass guard (VS-1R4; never a conflict's settling, VS-1R).
    Owner { allow_mass: bool },
}

/// A pull as it is reconciled.
#[derive(Clone, Copy)]
pub(crate) struct PulledItems<'a> {
    pub salt: &'a [u8],
    pub items: &'a [ExternalItem],
    pub complete: bool,
    /// What was read is written back ([`Pulled::writeback`]).
    pub writeback: bool,
    /// The vaults read whole ([`vs::PullBatch::vaults_listed`]).
    pub vaults_listed: Option<&'a BTreeSet<String>>,
}

/// How a run sends its write-backs.
struct Pushing<'a> {
    opened: &'a Opened,
    /// Where its pull ran, first asked.
    ran: Option<Ran>,
    asked: bool,
    key: Option<&'a VaultSecretKey>,
}

/// What a pull read, and where.
struct Pulled {
    items: Vec<ExternalItem>,
    complete: bool,
    truncated: bool,
    /// Whether what was read is written back: as the pull told
    /// ([`vs::PullBatch::supports_writeback`]), else as its provider says.
    writeback: bool,
    /// The vaults read whole, where the manager tells
    /// ([`vs::PullBatch::vaults_listed`]; a machine's pull does not).
    vaults_listed: Option<BTreeSet<String>>,
    ran: Ran,
}

/// One write-back, as sent.
struct Push {
    op: WritebackOp,
    item: ExternalItem,
    base: Option<String>,
    changed: std::collections::BTreeSet<v::ItemField>,
}

/// A write-back made ready: what is kept of it once it is answered.
struct Owed {
    queued: QueuedWriteback,
    prov: Provenance,
    op: WritebackOp,
    local_hash: String,
    local_fields: String,
}

/// The most write-backs the hub's own adapter is handed at once: a manager
/// that signs in for each call signs in once for them all, and no more
/// values than these are open together.
pub const PUSH_BATCH_MOST: usize = 25;

/// How many write-backs go at once where a source of `locality` syncs: a
/// machine is sent one an order.
fn batch_most(locality: SyncLocality) -> usize {
    match locality {
        SyncLocality::Hub => PUSH_BATCH_MOST,
        SyncLocality::MachinePool => 1,
    }
}

/// How long a batch of write-backs may take the hub's own adapter, from its
/// start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BatchTime {
    /// No item is begun later than this, but the first.
    start: std::time::Duration,
    /// The item under way ends by then: time for one whole call past `start`
    /// ([`vs::PUSH_CALL_MOST`]), so none is cut off for being begun late.
    item: std::time::Duration,
    /// The whole of it, its session closed ([`vs::PUSH_CLOSE_MOST`]).
    whole: std::time::Duration,
}

impl BatchTime {
    /// For `n` items, `one` call given [`hub_adapter_wait`]: a twelfth of it
    /// (15 s) more to begin them in for each beyond the first, never past four
    /// calls'.
    fn of(one: std::time::Duration, n: usize) -> BatchTime {
        let more = u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX);
        let start = one.saturating_add((one / 12).saturating_mul(more)).min(one * 4);
        let item = start + one * 2;
        BatchTime { start, item, whole: item + one / 4 }
    }
}

/// Why a write-back of the source's was given up on, the newest queued's,
/// where one is: what its status says while any is failed.
fn failed_writeback_code(keys: &Keys, source_id: &str) -> Option<String> {
    let failed = |name: &str| keys.provenance(name).is_some_and(|prov| prov.sync_state == SyncState::Failed);
    keys.writebacks(source_id).into_iter().rev().filter(|queued| failed(&queued.name)).find_map(|queued| queued.last_error)
}

/// Whether `status` tells an error a write-back may have met: not one that is
/// a pull's alone, or of where the source syncs.
fn may_be_writebacks(status: &VaultSourceStatus) -> bool {
    status.last_error_code.as_deref().is_some_and(|code| !matches!(code, "machine_away" | "mass_tombstone_guard" | LOCALITY_MISMATCH))
}

/// Whether the error `status` tells is a write-back's, of those a write-back
/// was refused with (`told`: [`told_by_writebacks`]): while its last pull
/// failed too, no other is taken for one.
fn writeback_told(status: &VaultSourceStatus, told: &BTreeSet<String>) -> bool {
    may_be_writebacks(status) && (status.consecutive_failures == 0 || status.last_error_code.as_ref().is_some_and(|code| told.contains(code)))
}

/// What the source's write-backs were last refused with: each still owed, and
/// its last run that failed, which knows it of one edited again since.
fn told_by_writebacks(keys: &Keys, source_id: &str) -> BTreeSet<String> {
    let of_run = failed_runs().get(source_id).map(|failed| failed.code.clone());
    keys.writebacks(source_id).into_iter().filter_map(|queued| queued.last_error).chain(of_run).collect()
}

/// `status` telling `code` as its last error, at `now` unless it told the
/// same already; none told where there is no code.
fn told_or_cleared(status: &mut VaultSourceStatus, code: Option<String>, now: Millis) {
    let code = code.map(|code| if v::error_code_ok(&code) { code } else { "provider_error".to_owned() });
    if status.last_error_code == code {
        return;
    }
    status.last_error_at = code.is_some().then_some(now);
    status.last_error_code = code;
}

/// Whether a source is still backing off after its last failures: within
/// [`v::retry_backoff_ms`] of its last error (VS-1R R2-3: from when it
/// failed, never from its next slot).
pub(crate) fn backing_off(status: &VaultSourceStatus, now: Millis) -> bool {
    status.consecutive_failures > 0 && status.last_error_at.is_some_and(|at| at + v::retry_backoff_ms(status.consecutive_failures) > now)
}

/// Whether a source's pull is due now: its slot come, or owed since its
/// machines were away; never while it backs off.
pub(crate) fn pull_due(status: &VaultSourceStatus, now: Millis) -> bool {
    !backing_off(status, now) && (status.next_pull_at.is_some_and(|at| at <= now) || status.due_when_online)
}

/// Whether its write-backs (`owed`: each one's tries so far, and when it was
/// queued) are due now: any owed, not while it backs off; and once one was
/// refused, while the source tells an error, only once a backoff passed since
/// (VS-1R R2-2), whether or not its last pull failed too. The backoff grows
/// with the runs that failed in a row (`runs`: each may have stopped at
/// another item) and is never less than the most tried one's.
///
/// An edit made after that error waits for no other's backoff, unless one
/// older was never tried either: the run then stopped before it, and would
/// again. With none tried yet, the error is no write-back's: a pull's, from
/// before the owner mended what it was of.
pub(crate) fn push_due(status: &VaultSourceStatus, owed: &[(u32, Millis)], runs: u32, now: Millis) -> bool {
    if owed.is_empty() || backing_off(status, now) {
        return false;
    }
    let tries = owed.iter().map(|(tries, _)| *tries).max().unwrap_or(0).max(runs);
    let Some(at) = status.last_error_at.filter(|_| tries > 0 && may_be_writebacks(status)) else { return true };
    let untried = || owed.iter().filter(|(tries, _)| *tries == 0).map(|(_, queued_at)| *queued_at);
    if untried().next().is_some() && untried().all(|queued_at| queued_at > at) {
        return true;
    }
    at + v::retry_backoff_ms(tries) <= now
}


#[cfg(test)]
mod tests;
