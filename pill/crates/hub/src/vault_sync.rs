//! Password manager sync (VS-1): the owner's sources (`vault.source_*`),
//! the hub's scheduler and reconciler, write-backs to two-way sources, and
//! settling a conflict (`vault.conflict_resolve`) and taking a login that
//! can't be read again (`vault.item_retake`).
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
//! clobbering either; one whose provenance, or whose write-back owed, cannot be
//! read here is left as it is, and told (`store_failed`), and nothing that
//! may be it is kept as new; one gone upstream (from a complete listing) is
//! tombstoned at once, unusable, and let go with its policy after
//! [`v::VAULT_TOMBSTONE_GRACE_MS`], whether or not its source is pulled again
//! ([`WayIn::tombstones_let_go`]). One in a vault the source's credential
//! opens no more is not gone: it is left as it is and the source halts
//! ([`SHARE_NOT_FOUND`]), until the vault is back or the owner's own sync says
//! its items may go (`allow_mass`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use pill_proto::vault::{self as v, ExternalItem, SecretKind, SyncDirection, SyncLocality, SyncMode, SyncState, VaultErrorSource, VaultSource, VaultSourceStatus};
use pill_proto::wire::WritebackOp;
use pill_proto::{Actor, Applied, Command, Envelope, Member, MemberRole, Millis, NodeId, Output, Rejected, Workspace, WORKSPACE_KEY};
use pill_vault_sync as vs;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::keys::authored::Before;
use crate::keys::synced::{Disposition, ItemSource, Provenance, QueuedWriteback, SyncedItems, UnreadItem};
use crate::keys::vault_lock::{is_vault_locked_err, VaultSecretKey};
use crate::keys::{is_unread_err, Keys, Typed};
use crate::way_in::WayIn;

/// How often the hub looks for a source due (a pull, a write-back, a
/// machine back): every minute.
pub const VAULT_SYNC_TICK_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// How many times a write-back is tried before it is marked failed.
pub const WRITEBACK_TRIES_MOST: u32 = 5;
/// What was kept here could not be read or written: `keys.db`'s error, no
/// manager's.
const STORE_FAILED: &str = "store_failed";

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
        Command::VaultSourceProbe(_) | Command::VaultSourceAdd(_) | Command::VaultSourceUpdate(_) | Command::VaultSourceDelete(_) | Command::VaultSourceSync(_) | Command::VaultConflictResolve(_) | Command::VaultItemRetake(_)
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
const SHARE_NOT_FOUND: &str = vs::SHARE_NOT_FOUND;

/// Whether `provider` is one the hub knows that never runs where a source
/// of `locality` syncs.
fn misplaced(provider: v::VaultProvider, locality: SyncLocality) -> bool {
    hub_registry().get(provider).is_some_and(|adapter| !adapter.capabilities().runs_at(locality))
}

/// `status` of `source`, as it is kept now, once a run of it failed at `now`
/// with `code`: halted where `halts`, or where the code alone says so.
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
    status.last_error_source = Some(VaultErrorSource::Pull);
    status.last_error_at = Some(now);
}

/// Whether `status` tells of vaults its source could not open: halted for it,
/// or, its owner having changed it since, not synced yet to tell otherwise.
fn tells_lost(status: &VaultSourceStatus) -> bool {
    status.last_error_code.as_deref() == Some(SHARE_NOT_FOUND) && (status.halted || !status.lost_vaults.is_empty())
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

/// Holds the names of `providers`' items in `keys`, for as long as what is
/// given is kept: which of them are taken, and the policies under them. Two
/// sources of one provider share its names, and [`Running`] is one source's
/// alone: a name one lets go is never taken by the other's pull before its
/// policy is gone too. Taken after [`Running`] and before [`WayIn::vault_writing`], in
/// the providers' own order; never held while a manager or a machine is
/// waited for.
pub(crate) async fn names_held(keys: &Keys, providers: BTreeSet<v::VaultProvider>) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
    let mut held = Vec::with_capacity(providers.len());
    for provider in providers {
        let names = {
            let mut all = keys.provider_names.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            #[cfg(test)]
            keys.names_unqueued.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            all.entry(provider).or_default().clone()
        };
        let turn = names.lock_owned();
        #[cfg(test)]
        let turn = telling_once_queued(turn, &keys.names_unqueued);
        held.push(turn.await);
    }
    held
}

/// `turn`, a wait for a lock, counted out of `unqueued` once it has the lock
/// or its place in the lock's queue: its first poll gives it one or the
/// other. Unconstrained, since a task that has used up its budget is put off
/// by that poll without a place.
#[cfg(test)]
async fn telling_once_queued<T>(turn: impl std::future::Future<Output = T>, unqueued: &std::sync::atomic::AtomicUsize) -> T {
    let mut turn = std::pin::pin!(tokio::task::unconstrained(turn));
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(std::future::Future::poll(turn.as_mut(), cx))).await;
    unqueued.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    match first {
        std::task::Poll::Ready(got) => got,
        std::task::Poll::Pending => turn.await,
    }
}

/// A source's write-back runs that failed, in a row.
struct FailedRuns {
    /// How many, to [`FAILED_RUNS_MOST`].
    runs: u32,
    /// What the last was refused with. Whose error the source tells is noted
    /// beside it ([`VaultSourceStatus::last_error_source`]): this says so only
    /// of one from before, which notes none ([`error_of`]).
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
/// and `credential` when given (else the one kept stays). What was there
/// before it, for [`Keys::undo_write`].
pub(crate) fn seal_source(keys: &Keys, id: &str, credential: Option<&str>, now: Millis) -> Result<Before, String> {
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
    keys.put_hub_secret_over(&name, &text, now)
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
/// or a TOTP key as its metadata alone (its username, urls and whether it
/// has a TOTP key), whether or not its values were read (VS-1R3 X1), so its
/// fingerprint is never the one a mirror of it has. Its values are fetched
/// when used.
pub(crate) fn normalize_for(item: &ExternalItem, mode: SyncMode) -> Result<Normal, &'static str> {
    if mode == SyncMode::JitMetadata {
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
/// metadata; None when there is nothing to keep. Refused where what is kept
/// does not read as a login (one with no password is none), or the two do not
/// fit in one secret: what it held is never lost unsaid.
pub(crate) fn login_with_unshown_kept(sealed: &str, kept: &str) -> Result<Option<(Zeroizing<String>, serde_json::Value)>, String> {
    let kept: crate::vault::PasswordIn = serde_json::from_str(kept).map_err(|_| crate::vault::KEPT_UNREAD.to_owned())?;
    if kept.password.is_empty() {
        return Err(crate::vault::KEPT_UNREAD.to_owned());
    }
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
    let (sealed, meta) = crate::vault::login_checked(&merged, true)?;
    crate::vault::fits_with_kept(&sealed)?;
    Ok(Some((sealed, meta)))
}

/// A `jit_metadata` item kept as its metadata alone: a login (its username,
/// urls and whether it has a TOTP key) or a TOTP key told by its kind;
/// anything else is skipped. Any value it came with is left out.
fn metadata_alone(item: &ExternalItem) -> Result<Normal, &'static str> {
    let mut bare = item.clone();
    vs::values_left_out(&mut bare);
    let item = &bare;
    let label = label_of(item);
    if !item.password.is_empty() {
        let mut given = crate::vault::PasswordIn::default();
        given.username = item.username.clone();
        given.password = item.password.clone();
        given.urls = item.urls.clone();
        let (stand_in, mut meta) = crate::vault::login_checked(&given, true).map_err(|_| "unreadable")?;
        let mut typed = Typed { kind: SecretKind::Password, label: Some(label), meta: None };
        let mut kept = item_of(&stand_in, &item.external_id, &typed).ok_or("unreadable")?;
        if item.totp_uri.is_some() {
            meta["has_totp"] = serde_json::Value::Bool(true);
            kept.totp_uri.clone_from(&item.totp_uri);
        }
        typed.meta = Some(meta);
        return Ok(Normal { sealed: Zeroizing::new(JIT_SEALED.to_owned()), typed, item: kept });
    }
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

/// The item a kept value reads as, for its fingerprint and a write-back. None
/// for one fetched live: its marker holds no value, and read as a login it is
/// one with every field blank, which sent would blank its manager's.
pub(crate) fn item_of(sealed: &str, external_id: &str, typed: &Typed) -> Option<ExternalItem> {
    if crate::vault::is_jit(sealed) {
        return None;
    }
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
            // gives the same fingerprint whichever way it was written. Never
            // what a manager is sent ([`as_sent`]).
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
    out.insert(URLS_GIVEN.to_owned(), vs::url_fingerprints(salt, &item.urls).into_iter().collect::<Vec<_>>().join(" "));
    serde_json::to_string(&out).unwrap_or_default()
}

/// Beside the fields of [`field_hashes`]: each url the item had here, by its
/// own fingerprint. A pull carries only the first of an entry's many
/// ([`vs::URLS_MOST`]), and which those are changes as one is let go: noted,
/// one that was never here is not taken for one let go of.
const URLS_GIVEN: &str = "UrlsGiven";

/// The urls noted at the last sync ([`URLS_GIVEN`]); None where none were.
fn urls_given(kept: Option<&str>) -> Option<BTreeSet<String>> {
    hashes_noted(kept)?.get(URLS_GIVEN).map(|given| given.split_whitespace().map(str::to_owned).collect())
}

/// `kept` ([`field_hashes`]) without the urls noted: what a manager has is told
/// by what its last pull carried instead.
fn without_urls_given(kept: Option<&str>) -> Option<String> {
    let mut noted = hashes_noted(kept)?;
    noted.remove(URLS_GIVEN);
    serde_json::to_string(&noted).ok()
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
    let before = hashes_noted(kept);
    v::ItemField::ALL.into_iter().filter(|field| before.as_ref().is_none_or(|before| before.get(&format!("{field:?}")) != now.get(&format!("{field:?}")))).collect()
}

/// The fingerprints of [`field_hashes`] read back; None where none were kept.
fn hashes_noted(kept: Option<&str>) -> Option<std::collections::BTreeMap<String, String>> {
    kept.and_then(|text| serde_json::from_str(text).ok())
}

/// What is noted ([`field_hashes`]) of `item`, kept here as `prov` says, as it
/// is to be sent whole over its manager's: nothing, so every field goes; or its
/// label alone, where upstream's reads as it here ([`label_of`]). Sent all the
/// same, it would rename there one with no title, or with joiners in it, and
/// the owner was shown no difference.
///
/// Told now, in conflict: what upstream's reads as is not kept past it.
fn noted_as_whole(salt: &[u8], item: &ExternalItem, prov: &Provenance) -> Option<String> {
    let label = v::ItemField::Label;
    let seen: serde_json::Value = serde_json::from_str(prov.upstream_meta.as_deref()?).ok()?;
    (seen.get("label")?.as_str()? == item.label.trim()).then(|| serde_json::json!({ format!("{label:?}"): field_hash(salt, label, item.label.trim()) }).to_string())
}

/// Whether every field was noted at the last sync: not so of one owed whole
/// ([`noted_as_whole`]).
fn all_noted(kept: Option<&str>) -> bool {
    hashes_noted(kept).is_some_and(|noted| v::ItemField::ALL.iter().all(|field| noted.contains_key(&format!("{field:?}"))))
}

/// Whether `field` of `item`, kept here, is all its manager could have there,
/// as far as Pill knows: sent whole over the manager's, one that is not would
/// erase what was never read, or never shown to the owner as lost.
///
/// A TOTP key alone keeps no username, password, url or note, whatever its
/// manager has. A blank TOTP key or note may be one a pull could not read
/// (`steam://`), or one added upstream since. And a label, a note or urls as
/// long as they are kept at most may have been cut by a pull.
fn held_whole(item: &ExternalItem, field: v::ItemField) -> bool {
    use v::ItemField as F;
    match field {
        // One cut at a space, then trimmed, is one shorter.
        F::Label => !item.label.trim().is_empty() && item.label.chars().count() + 1 < v::SECRET_LABEL_MOST,
        F::TotpUri => item.totp_uri.as_deref().is_some_and(|uri| !uri.trim().is_empty()),
        _ if item.kind == SecretKind::Totp => false,
        F::Urls => item.urls.len() < crate::vault::LOGIN_URLS_MOST,
        // One cut within a character is up to three bytes shorter.
        F::Notes => item.notes.as_deref().is_some_and(|notes| !notes.is_empty() && notes.len() + 3 < crate::vault::LOGIN_NOTES_MOST),
        F::Username | F::Password => true,
        F::Unknown => false,
    }
}

/// `item`, kept here as `prov` says, as a write-back sends it, and the fields
/// of it that are written: every one of a new item; over one its manager has,
/// those changed here since its last sync, and each nothing was noted of then
/// that Pill has whole ([`held_whole`]). The one answer for what its manager is
/// asked to take and what it is then sent.
///
/// A TOTP key goes as the URI any app reads, never as it is sealed here: so it
/// is asked of `item` as it is fingerprinted, and what it gives never is.
fn as_sent(salt: &[u8], mut item: ExternalItem, prov: &Provenance) -> Result<(ExternalItem, BTreeSet<v::ItemField>), String> {
    let mut fields = changed_fields(salt, &item, prov.field_hashes.as_deref());
    if prov.external_hash.is_none() {
        fields = v::ItemField::ALL.into();
    } else {
        let noted = hashes_noted(prov.field_hashes.as_deref()).unwrap_or_default();
        fields.retain(|field| noted.contains_key(&format!("{field:?}")) || held_whole(&item, *field));
    }
    if item.kind == SecretKind::Totp {
        let sealed = Zeroizing::new(item.totp_uri.take().unwrap_or_default());
        item.totp_uri = Some(crate::vault::totp_uri_of(&sealed)?.to_string());
    }
    Ok((item, fields))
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
    /// Those vaults, each with how many of its items are kept.
    pub lost_vaults: Vec<v::LostVault>,
    /// Items kept whose provenance, or whose write-back owed, could not be
    /// read: each left as it was.
    pub unread: u32,
    /// A value kept of an item fetched live was sealed over: the file is to be
    /// left with nothing of it ([`scrub_after`]).
    pub let_go: bool,
    /// An item is among them, not a write-back owed alone: the pull is not
    /// whole until one reads it.
    pub left_unread: bool,
}

/// The name a new item is kept under: its namespaced name, told apart by
/// its id's digest when taken.
fn new_name(keys: &Keys, source: &VaultSource, item: &ExternalItem, label: &str) -> Result<Option<String>, String> {
    let plain = vs::vault_key(source.provider, item.vault.as_deref(), label);
    if !keys.try_secret_kept(&plain)? {
        return Ok(Some(plain));
    }
    let told = vs::keys::vault_key_disambiguated(source.provider, item.vault.as_deref(), label, &source.id, &item.external_id);
    Ok((!keys.try_secret_kept(&told)?).then_some(told))
}

/// What is kept of `source`'s items. Of those that could not be read, only the
/// ones that may be its own.
fn kept_of(keys: &Keys, source: &VaultSource) -> Result<SyncedItems, String> {
    let mut kept = keys.try_synced_items(&source.id)?;
    kept.unread.retain(|item| item.may_be_of(source.provider));
    Ok(kept)
}

/// Every id `kept` has of its manager's, read whole or not.
fn ids_kept(kept: &SyncedItems) -> HashSet<&str> {
    let read = kept.items.iter().map(|(_, prov)| prov.external_id.as_str());
    read.chain(kept.unread.iter().filter_map(|item| item.external_id.as_deref())).collect()
}

/// Whether the manager gives an item it has another id: one kept that is in a
/// pull no more may then be there under a new one.
fn gives_new_ids(source: &VaultSource) -> bool {
    source.provider == v::VaultProvider::ProtonPass
}

/// What of a Proton Pass id is the item's own, whichever vault or share it
/// names before it.
fn item_id(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, item_id)| item_id)
}

/// The items of a pull that may be one kept here but not read: none is kept as
/// a new one, nor given to another item kept, until that one is read.
#[derive(Default)]
struct Unplaced<'a> {
    ids: HashSet<&'a str>,
    /// Where [`gives_new_ids`]: what an item kept may be told to be one of
    /// them by, as [`adopt_vault_ids`] and [`adopt_moved_proton_items`] tell.
    item_ids: HashSet<&'a str>,
    hashes: HashSet<String>,
}

impl<'a> Unplaced<'a> {
    /// Those of `pulled`, of what is `kept` before any of it is taken. An item
    /// not read, but in the pull by its own id, is that one and no other.
    fn of(source: &VaultSource, pulled: &PulledItems<'a>, kept: &SyncedItems) -> Unplaced<'a> {
        let mut unplaced = Unplaced::default();
        let (gives_new_ids, items) = (gives_new_ids(source), pulled.items);
        let ids: HashSet<&str> = items.iter().map(|item| item.external_id.as_str()).collect();
        let lost: Vec<&UnreadItem> = kept.unread.iter().filter(|item| item.external_id.as_deref().is_none_or(|id| gives_new_ids && !ids.contains(id))).collect();
        if lost.is_empty() {
            return unplaced;
        }
        let known = ids_kept(kept);
        for item in items.iter().filter(|item| !known.contains(item.external_id.as_str())) {
            let id = item.external_id.as_str();
            // One that cannot be kept has none, and may be one kept all the same.
            let hash = normalize_for(item, source.mode).ok().map(|normal| vs::item_hash(pulled.salt, &normal.item));
            let may_be = |lost: &&UnreadItem| match (&lost.external_id, &lost.synced_hash) {
                (Some(was), Some(was_hash)) => item_id(was) == item_id(id) || (hash.is_some() && *was_hash == hash),
                _ => true,
            };
            if !lost.iter().any(may_be) {
                continue;
            }
            unplaced.ids.insert(id);
            // Out of scope, it holds back nothing that goes.
            if gives_new_ids && vs::scope_takes(&source.scope, item) {
                unplaced.item_ids.insert(item_id(id));
                unplaced.hashes.extend(hash);
            }
        }
        unplaced
    }

    /// Whether an item kept as `prov`, in the pull no more, may be one of them.
    fn may_have(&self, prov: &Provenance) -> bool {
        self.item_ids.contains(item_id(&prov.external_id)) || prov.synced_hash.as_ref().is_some_and(|hash| self.hashes.contains(hash))
    }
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
/// one said to be in another vault may only be hidden, and is left alone. An
/// `unplaced` one is given to none.
fn adopt_vault_ids(keys: &Keys, source: &VaultSource, items: &[ExternalItem], complete: bool, unplaced: &Unplaced<'_>) -> Result<(), String> {
    if !gives_new_ids(source) {
        return Ok(());
    }
    let here = kept_of(keys, source)?;
    let (rows, kept) = (&here.items, ids_kept(&here));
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
        old.entry(item_id(&row.1.external_id)).or_default().push(row);
    }
    for (item_id, named) in new {
        let mut named = named.into_iter();
        let (Some((external_id, upstream)), None) = (named.next(), named.next()) else { continue };
        if unplaced.ids.contains(external_id) {
            continue;
        }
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

/// Whether an item kept as `prov` is to be let go of once it is gone upstream
/// ([`gone_let_go`]): not deleted already, but where the two are in conflict
/// over that, which is then told as gone there.
fn may_go(prov: &Provenance) -> bool {
    !prov.tombstoned() || gone_now_in_conflict(prov)
}

/// Whether an item kept as `prov` is upstream still as far as is known: one
/// that [`may_go`], but for an edit made here that met a delete there. That one
/// is known to be gone, so its vault is never told as lost for it; it is still
/// of its vault, and its edit is kept as that goes.
fn there_still(prov: &Provenance) -> bool {
    may_go(prov) && !gone_in_conflict(prov)
}

/// Whether an item not in a whole pull is of a vault the source's credential
/// opens no more, so nothing is known of it: never one the owner left out,
/// nor one known to be gone already (which would else halt its source at
/// every pull once its vault is let go). One deleted here and in conflict over
/// it is: it is not told as gone there while its vault is not read.
fn in_lost_vault(source: &VaultSource, prov: &Provenance, listed: Option<&BTreeSet<String>>) -> bool {
    there_still(prov) && vault_unlisted(prov, listed) && !vault_left_out(source, prov)
}

/// The manager's id of the vault an item is kept from; empty for one whose id
/// names none.
fn vault_id_of(prov: &Provenance) -> &str {
    prov.external_id.split_once(':').map_or("", |(vault, _)| vault.trim())
}

/// Whether `source`'s scope names the vault an item is kept from, by its name
/// as last synced.
fn scope_names(source: &VaultSource, prov: &Provenance) -> bool {
    prov.vault.as_deref().map(str::trim).filter(|vault| !vault.is_empty()).is_some_and(|vault| source.scope.vaults.iter().any(|name| name.trim().eq_ignore_ascii_case(vault)))
}

/// The vaults `items` are kept from, by id, each with how many. One's name is
/// that of its item synced last. Those whose ids name no vault are told apart
/// by its name, never as one vault: no id says which of them would be let go.
fn lost_vaults_of<'a>(items: impl Iterator<Item = &'a Provenance>) -> Vec<v::LostVault> {
    let mut lost: BTreeMap<(&str, String), (v::LostVault, Option<Millis>)> = BTreeMap::new();
    for prov in items {
        let id = vault_id_of(prov);
        let unnamed = if id.is_empty() { prov.vault.as_deref().unwrap_or_default().trim().to_ascii_lowercase() } else { String::new() };
        let (vault, named_at) = lost.entry((id, unnamed)).or_insert_with(|| (v::LostVault { id: id.to_owned(), ..Default::default() }, None));
        vault.items = vault.items.saturating_add(1);
        if let Some(name) = prov.vault.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            if vault.name.is_empty() || prov.synced_at > *named_at {
                vault.name = name.to_owned();
                *named_at = prov.synced_at;
            }
        }
    }
    lost.into_values().map(|(vault, _)| vault).take(v::LOST_VAULTS_MOST).collect()
}

/// The vaults a refused pull says the source's scope names and its credential
/// opens none of by that name (`names`), each with what is kept of it, and
/// what it is called now where it is among those it does open (`open`). None
/// of a name the scope has had taken out since (`source`, as it is kept now).
///
/// Then those the scope names no more that it opens no more either, whose
/// logins are here still: nothing lets them go while the pull is refused.
fn lost_from_scope(keys: &Keys, source: &VaultSource, names: &[String], open: &[vs::OpenVault]) -> Vec<v::LostVault> {
    let items: Vec<Provenance> = keys.synced_items(&source.id).into_iter().map(|(_, prov)| prov).filter(there_still).collect();
    let opened = |id: &str| open.iter().find(|vault| !id.is_empty() && vault.ids.contains(id));
    let mut lost: Vec<v::LostVault> = Vec::new();
    for name in names {
        let is = |other: &str| other.trim().eq_ignore_ascii_case(name);
        if lost.iter().any(|vault| is(&vault.name)) || !source.scope.vaults.iter().any(|named| is(named)) {
            continue;
        }
        let of_it = lost_vaults_of(items.iter().filter(|prov| prov.vault.as_deref().is_some_and(is)));
        let none = of_it.is_empty().then(v::LostVault::default);
        lost.extend(of_it.into_iter().chain(none).map(|vault| {
            let renamed_to = opened(&vault.id).map(|now| now.name.clone()).filter(|now| !now.is_empty() && !is(now));
            v::LostVault { name: name.clone(), in_scope: true, renamed_to, ..vault }
        }));
    }
    let named = vaults_named(source, items.iter());
    lost.extend(lost_vaults_of(items.iter().filter(|prov| {
        let id = vault_id_of(prov);
        !id.is_empty() && !named.contains(id) && opened(id).is_none()
    })));
    lost.truncate(v::LOST_VAULTS_MOST);
    lost
}

/// The ids of the vaults of `items` that `source`'s scope names, by the name
/// of any item of theirs.
fn vaults_named<'a>(source: &VaultSource, items: impl Iterator<Item = &'a Provenance>) -> BTreeSet<&'a str> {
    items.filter(|prov| scope_names(source, prov)).map(vault_id_of).collect()
}

/// Whether an item in conflict with upstream's version is one with nothing
/// there once it is let go of: what the owner said settled it as far as it
/// goes, and is told as a conflict of that sync.
fn gone_now_in_conflict(prov: &Provenance) -> bool {
    prov.sync_state == SyncState::Conflict && prov.external_hash.is_some()
}

/// Lets go of one item kept as `prov`, gone upstream: unusable at once, kept
/// for its grace. A change made here and owed there is never dropped, but a
/// conflict from then on; one whose write-back is not read is left as it is.
fn gone_let_go(keys: &Keys, source: &VaultSource, name: &str, prov: &Provenance, now: Millis, done: &mut Reconciled, unread: &mut BTreeSet<String>) -> Result<(), String> {
    let mut kept = prov.clone();
    // A conflict stays one while upstream is gone (VS-1R R2-1): its
    // local edit stays owed, never let go by a later pull.
    if prov.sync_state == SyncState::Conflict {
        if prov.external_hash.is_some() {
            kept.external_hash = None;
            // Upstream's side is gone: nothing of it to compare.
            kept.upstream_meta = None;
            keys.set_provenance(name, &kept)?;
        }
        return Ok(());
    }
    // Not read, never "nothing owed": it may be the owner's edit.
    let owed = match keys.try_writeback_of(&source.id, name) {
        Ok(owed) => owed,
        Err(why) => {
            eprintln!("pill-hub: the write-back of `{name}` owed to source `{}` could not be read, and it is left as it is: {why}", source.id);
            unread.insert(name.to_owned());
            return Ok(());
        }
    };
    if matches!(prov.sync_state, SyncState::Pending | SyncState::Failed) && owed.is_some_and(|queued| queued.op == "upsert") {
        // Edited here, deleted there: the owner settles it.
        kept.sync_state = SyncState::Conflict;
        kept.external_hash = None;
        keys.set_provenance(name, &kept)?;
        done.conflicts += 1;
        return Ok(());
    }
    kept.sync_state = SyncState::Tombstoned;
    kept.tombstoned_at = Some(now);
    if owes_upstream(prov) {
        done.let_go |= settled_as(keys, source, name, &kept, now)?;
    } else {
        keys.set_provenance(name, &kept)?;
    }
    keys.writeback_done(&source.id, name)?;
    done.tombstoned += 1;
    Ok(())
}

/// Lets go of what is kept of the vaults the owner says are gone for good
/// (`gone`, by id), where the pull was refused for another its scope names
/// and read nothing: his word needs none of it. Never one the credential
/// opens (`open`), nor one the scope names still.
fn vaults_let_go(keys: &Keys, source: &VaultSource, gone: &BTreeSet<String>, open: &[vs::OpenVault], now: Millis) -> Result<Reconciled, String> {
    let mut done = Reconciled::default();
    let kept = kept_of(keys, source)?;
    let named = vaults_named(source, kept.items.iter().map(|(_, prov)| prov).filter(|prov| may_go(prov)));
    let mut unread: BTreeSet<String> = kept.unread.iter().map(|item| item.name.clone()).collect();
    for (name, prov) in &kept.items {
        let id = vault_id_of(prov);
        let goes = !id.is_empty() && gone.contains(id) && !named.contains(id) && !open.iter().any(|vault| vault.ids.contains(id));
        if goes && may_go(prov) {
            done.conflicts += u32::from(gone_now_in_conflict(prov));
            gone_let_go(keys, source, name, prov, now, &mut done, &mut unread)?;
        }
    }
    done.unread = unread.len() as u32;
    Ok(done)
}

/// Proton Pass's logins moved to another vault: it gives one so moved a new
/// id there, so the item kept is given that id and vault, and its name, its
/// policy and what it owes upstream stay. Before anything of the pull is taken.
///
/// Only by the fingerprint both have, and only where that tells one from one:
/// a single item kept that is in the pull no more, from a vault the pull read
/// (one it did not may have it still), and a single new one, in another vault,
/// which is not `unplaced`.
fn adopt_moved_proton_items(keys: &Keys, source: &VaultSource, pulled: &PulledItems<'_>, unplaced: &Unplaced<'_>) -> Result<(), String> {
    if !gives_new_ids(source) || !pulled.complete {
        return Ok(());
    }
    let here = kept_of(keys, source)?;
    let (rows, kept) = (&here.items, ids_kept(&here));
    let ids: HashSet<&str> = pulled.items.iter().map(|item| item.external_id.as_str()).collect();
    // Fetched live, the fingerprint kept is of its metadata alone, which two
    // logins may share: its revision there, of all it holds, tells instead.
    let live = source.mode == SyncMode::JitMetadata;
    let mut vanished: HashMap<&str, Vec<&(String, Provenance)>> = HashMap::new();
    for row in rows {
        let prov = &row.1;
        let from_read = pulled.vaults_listed.is_none_or(|listed| prov.external_id.split_once(':').is_some_and(|(vault, _)| listed.contains(vault.trim())));
        if prov.tombstoned() || gone_in_conflict(prov) || ids.contains(prov.external_id.as_str()) || !from_read {
            continue;
        }
        if let Some(hash) = if live { prov.external_hash.as_deref() } else { prov.synced_hash.as_deref() } {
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
            let hash = vs::item_hash(pulled.salt, &normal.item);
            new.entry(if live { revision_of(item, &hash) } else { hash }).or_default().push(item);
        }
    }
    for (hash, rows) in vanished {
        let ([(name, prov)], Some([upstream])) = (rows.as_slice(), new.get(hash).map(Vec::as_slice)) else { continue };
        if unplaced.ids.contains(upstream.external_id.as_str()) {
            continue;
        }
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

/// An upstream item's revision: its manager's, else its fingerprint (`hash`).
fn revision_of(upstream: &ExternalItem, hash: &str) -> String {
    if upstream.external_hash.is_empty() { hash.to_owned() } else { upstream.external_hash.clone() }
}

/// The provenance of `upstream` as `source` just read it: `hash` and `fields`
/// are the fingerprints of what is kept of it.
fn synced_from(source: &VaultSource, upstream: &ExternalItem, hash: &str, fields: &str, read_only: bool, sync_state: SyncState, now: Millis) -> Provenance {
    Provenance {
        source_id: source.id.clone(),
        external_id: upstream.external_id.clone(),
        external_hash: Some(revision_of(upstream, hash)),
        synced_hash: Some(hash.to_owned()),
        external_updated_at: upstream.external_updated_at,
        synced_at: Some(now),
        read_only,
        sync_state,
        tombstoned_at: None,
        field_hashes: Some(fields.to_owned()),
        vault: vault_of(upstream),
        upstream_meta: None,
    }
}

/// Whether what is kept as `name` is not what a source of `mode` keeps: a
/// value where it is fetched live, or no value where it is mirrored. One that
/// cannot be opened is not said to be.
fn kept_otherwise(keys: &Keys, name: &str, mode: SyncMode, key: Option<&VaultSecretKey>) -> bool {
    matches!(keys.secret_for_upkeep(name, key), Ok(Some(text)) if crate::vault::is_jit(&text) != (mode == SyncMode::JitMetadata))
}

/// Seals the JIT marker over the value kept as `name`, which its source
/// fetches live from now on. What it was last synced as goes with the value:
/// mirrored again, the next pull takes it as changed and keeps its value.
fn value_let_go(keys: &Keys, name: &str, prov: &Provenance, now: Millis) -> Result<(), String> {
    let typed = keys.try_secret_typed(name)?.unwrap_or_default();
    let kept = Provenance { synced_hash: None, field_hashes: None, ..prov.clone() };
    keys.put_synced_secret(name, JIT_SEALED, now, &typed, &kept).map(|_| ())
}

/// Whether what is kept as `name` may be a value: not the JIT marker, or not
/// known to be, as it does not open (the Vault password locks it, say).
fn may_hold_value(keys: &Keys, name: &str, key: Option<&VaultSecretKey>) -> bool {
    match keys.secret_for_upkeep(name, key) {
        Ok(Some(text)) => !crate::vault::is_jit(&text),
        Ok(None) => false,
        Err(_) => true,
    }
}

/// Whether what is kept as `name` opens, and is not the JIT marker: not known of
/// one that does not (the Vault password locks it, say).
fn holds_open_value(keys: &Keys, name: &str, key: Option<&VaultSecretKey>) -> bool {
    matches!(keys.secret_for_upkeep(name, key), Ok(text) if text.as_deref().is_none_or(|text| !crate::vault::is_jit(text)))
}

/// Sets `name`'s provenance to `prov`, by which its manager is owed no value of
/// it any more; where `source` is fetched live, its value goes in the same
/// write. Whether one did, which the caller then has scrubbed from the file.
fn settled_as(keys: &Keys, source: &VaultSource, name: &str, prov: &Provenance, now: Millis) -> Result<bool, String> {
    if source.mode == SyncMode::JitMetadata && may_hold_value(keys, name, None) {
        return value_let_go(keys, name, prov, now).map(|()| true);
    }
    keys.set_provenance(name, prov).map(|_| false)
}

/// Whether what an item kept as `prov` owes can never be sent, and no pull
/// would settle it: its source is fetched live, and pull only by now.
fn owes_for_good(source: &VaultSource, prov: &Provenance) -> bool {
    source.mode == SyncMode::JitMetadata && source.direction == SyncDirection::PullOnly && matches!(prov.sync_state, SyncState::Pending | SyncState::Failed)
}

/// Lets go of every value still kept here of `source`, which is fetched live,
/// those gone upstream too. Never of an edit its manager is owed, or its owner
/// is to settle: that value is a change made here alone, and goes once it is
/// sent or settled. A delete owed needs no value. What is owed for good
/// ([`owes_for_good`]) is made a conflict, for the owner to settle.
///
/// Until each was let go once ([`Keys::holds_no_value`]), one that does not
/// open is taken for a value: sealing over it opens nothing. What is left in
/// the file by a hub stopped before it scrubbed it goes then too, and what
/// another program reading it held up at a later look, which seals nothing
/// again ([`Keys::left_in_file`]). One whose source is not read is left as it
/// is, and all are looked through again once it is. Whether any was made a
/// conflict.
fn values_let_go(keys: &Keys, source: &VaultSource, key: Option<&VaultSecretKey>, now: Millis) -> bool {
    let kept = match kept_of(keys, source) {
        Ok(kept) => kept,
        Err(why) => {
            eprintln!("pill-hub: what is kept of source `{}`, which is fetched live, was not read: {why}", source.id);
            return false;
        }
    };
    let unread: BTreeSet<String> = kept.unread.into_iter().map(|item| item.name).collect();
    let first = keys.holds_no_value_but(&source.id).as_ref() != Some(&unread);
    let (mut conflicts, mut let_go, mut all) = (false, false, true);
    for (name, mut prov) in kept.items {
        let mut done = Ok(());
        if owes_for_good(source, &prov) {
            prov.sync_state = SyncState::Conflict;
            prov.read_only = true;
            done = keys.set_provenance(&name, &prov).map(|_| conflicts = true);
        }
        let deletes = || matches!(keys.try_writeback_of(&source.id, &name), Ok(Some(queued)) if queued.op == "delete");
        if done.is_ok() && (!owes_upstream(&prov) || deletes()) {
            let holds = if first { may_hold_value(keys, &name, key) } else { kept_otherwise(keys, &name, source.mode, key) };
            if holds {
                done = value_let_go(keys, &name, &prov, now).map(|()| let_go = true);
            }
        }
        if let Err(why) = done {
            eprintln!("pill-hub: the value kept of `{name}`, which source `{}` fetches live now, was not let go: {why}", source.id);
            all = false;
        }
    }
    if let_go || (first && all) || keys.left_in_file(&source.id) {
        all &= scrubbed(keys, source);
    }
    if first && all {
        if let Err(why) = keys.note_holds_no_value(&source.id, &unread) {
            eprintln!("pill-hub: that no value is kept of source `{}` was not noted, and it is looked through again: {why}", source.id);
        }
    }
    conflicts
}

/// Has nothing left in the file of a value of `source` just let go. Where
/// something is, that is noted, and the next tick scrubs it again and seals
/// nothing ([`WayIn::live_values_swept`]). False where it could not be noted:
/// the source is then looked through again.
fn scrubbed(keys: &Keys, source: &VaultSource) -> bool {
    let done = keys.written_over_scrubbed().unwrap_or_else(|why| {
        eprintln!("pill-hub: a value let go may stay in the free pages of keys.db a while: {why}");
        false
    });
    if done {
        return true;
    }
    if let Err(why) = keys.note_left_in_file(&source.id) {
        eprintln!("pill-hub: that a value of source `{}` may be in the free pages of keys.db still was not noted: {why}", source.id);
        looked_through_again(keys, &source.id);
        return false;
    }
    true
}

/// Has the next tick look through source `id` for values kept of it.
fn looked_through_again(keys: &Keys, id: &str) {
    if let Err(why) = keys.may_hold_values(id) {
        eprintln!("pill-hub: that source `{id}` is to be looked through for values again was not noted: {why}");
    }
}

/// [`scrubbed`] after what a pull of `source` did, where a value was let go by
/// it, or may have been before it failed.
fn scrub_after(keys: &Keys, source: &VaultSource, done: &Result<Reconciled, String>) {
    if source.mode == SyncMode::JitMetadata && done.as_ref().map_or(true, |done| done.let_go) {
        scrubbed(keys, source);
    }
}

/// One pulled batch reconciled into the vault (see the module's notes).
/// `complete`: the batch is every item in scope, so one not in it is gone.
/// `allow_mass`: the owner said so of this sync, which tombstones however many are
/// missing (else more than [`MASS_TOMBSTONE_SHARE`]% of a source's live
/// items missing at once tombstones none: `guarded`), and lets go of those in
/// a vault the pull did not list (else each is left as it is:
/// `missing_vault`). [`PulledItems::vaults_gone`] says the last of the vaults
/// it names alone, and lifts nothing for the rest; those go though the batch
/// is not whole, as nothing it left out is of a vault it could not open.
///
/// `key`: the vault's, of the owner's own unlocked screen that asked for
/// this pull; none of a scheduled one's.
pub(crate) fn reconcile(keys: &Keys, source: &VaultSource, pulled: &PulledItems<'_>, allow_mass: bool, key: Option<&VaultSecretKey>, now: Millis) -> Result<Reconciled, String> {
    let PulledItems { salt, items, complete, writeback, vaults_listed, vaults_open, vaults_gone } = *pulled;
    // Kept, but not read: an item of the pull told by no id kept may be one of
    // these, and no other's until it is read.
    let before = kept_of(keys, source)?;
    let unplaced = Unplaced::of(source, pulled, &before);
    adopt_vault_ids(keys, source, items, complete, &unplaced)?;
    adopt_moved_proton_items(keys, source, pulled, &unplaced)?;
    let not_read = before.unread;
    let is_unread = |external_id: &str| not_read.iter().any(|item| item.external_id.as_deref() == Some(external_id));
    for item in &not_read {
        eprintln!("pill-hub: where `{}` was synced from could not be read, and source `{}`'s pull leaves it as it is", item.name, source.id);
    }
    let mut unread: BTreeSet<String> = not_read.iter().map(|item| item.name.clone()).collect();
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
        let revision = revision_of(upstream, &upstream_hash);
        let fresh = |state: SyncState| synced_from(source, upstream, &upstream_hash, &upstream_fields, read_only, state, now);
        let Some(name) = keys.try_synced_name_of(&source.id, &upstream.external_id)? else {
            if is_unread(&upstream.external_id) || unplaced.ids.contains(upstream.external_id.as_str()) {
                done.skipped += 1;
                continue;
            }
            let label = normal.typed.label.clone().unwrap_or_default();
            let Some(name) = new_name(keys, source, upstream, &label)? else {
                done.skipped += 1;
                continue;
            };
            // A JIT source keeps metadata alone: no value is sealed.
            let sealed = sealed_for_mode(source, &normal);
            keys.put_synced_secret(&name, &sealed, now, &normal.typed, &fresh(SyncState::Synced))?;
            done.added += 1;
            continue;
        };
        // Not read, never "as synced": an edit made here may be owed, and
        // upstream's version would be written over it.
        let prov = match keys.try_provenance(&name) {
            Ok(prov) => prov.unwrap_or_default(),
            Err(why) => {
                if unread.insert(name.clone()) {
                    eprintln!("pill-hub: what source `{}` synced as `{name}` could not be read, and is left as it is: {why}", source.id);
                }
                continue;
            }
        };
        // Deleted here, its delete owed upstream: left as it is until the
        // write-back runs.
        if prov.tombstoned() && prov.sync_state == SyncState::Pending {
            done.unchanged += 1;
            continue;
        }
        let was_gone = prov.tombstoned();
        let local_changed = owes_upstream(&prov);
        // Changed here while it was mirrored, and fetched live since: the two
        // fingerprints are of different things, and its revision tells.
        let same_there = source.mode == SyncMode::JitMetadata && matches!(prov.sync_state, SyncState::Pending | SyncState::Failed) && prov.external_hash.as_deref() == Some(revision.as_str());
        // Never "as synced" with a value kept that is fetched live, nor with
        // none that is mirrored, whatever the fingerprints say.
        // Nor is what is never sent left owed, or made so again once it is a
        // conflict: pull only and fetched live, the owner settles it.
        let never_sent = local_changed && source.mode == SyncMode::JitMetadata && source.direction == SyncDirection::PullOnly;
        let upstream_changed = never_sent || (prov.synced_hash.as_deref() != Some(upstream_hash.as_str()) && !same_there) || (!local_changed && kept_otherwise(keys, &name, source.mode, key));
        // Deleted here, and upstream's to be kept the one way to settle it (its
        // source is pull only or fetched live, or no value of it is here to
        // push, or none that opens to tell): found there still, it is used by
        // no one until the owner does.
        let stays_deleted = was_gone && local_changed && (source.direction == SyncDirection::PullOnly || source.mode == SyncMode::JitMetadata || !holds_open_value(keys, &name, key));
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
                let held = source.mode == SyncMode::JitMetadata && !keys.holds_no_value(&source.id) && may_hold_value(keys, &name, key);
                keys.put_synced_secret(&name, &sealed, now, &normal.typed, &fresh(SyncState::Synced))?;
                done.let_go |= held;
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
                // Not for a delete given up on, of one fetched live: its
                // fingerprint tells of no new password there, and the delete
                // is checked against what was there as it was made.
                let unseen = was_gone && source.mode == SyncMode::JitMetadata && prov.sync_state == SyncState::Failed && prov.external_hash.is_some();
                if !unseen {
                    kept.external_hash = Some(revision.clone());
                }
                kept.vault = vault_of(upstream).or(kept.vault.take());
                kept.read_only = read_only;
                kept.tombstoned_at = kept.tombstoned_at.filter(|_| stays_deleted);
                if kept.sync_state == SyncState::Conflict && !stays_deleted {
                    // Upstream is back where the conflict began: only the
                    // local change is left, owed again. Never a delete that
                    // stays the owner's to settle: no push would send it, or
                    // the fingerprint does not say upstream is back (fetched
                    // live, it leaves out the password).
                    kept.sync_state = SyncState::Pending;
                }
                if kept.sync_state == SyncState::Conflict {
                    // Still the owner's to settle, by what is there now.
                    kept.upstream_meta = upstream_meta_of(&normal.item);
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
                    // Nor is it known of one not read: left as it is for the
                    // next pull, never made a conflict, and the others pulled.
                    Err(why) => {
                        eprintln!("pill-hub: `{name}`, synced by source `{}`, could not be read, and it is left as it is: {why}", source.id);
                        unread.insert(name.clone());
                        continue;
                    }
                };
                // The same of what is noted of it.
                let typed = match keys.try_secret_typed(&name) {
                    Ok(typed) => typed.unwrap_or_default(),
                    Err(why) => {
                        eprintln!("pill-hub: what is noted of `{name}`, synced by source `{}`, could not be read, and it is left as it is: {why}", source.id);
                        unread.insert(name.clone());
                        continue;
                    }
                };
                let local_hash = local.as_deref().and_then(|text| item_of(text, &upstream.external_id, &typed)).map(|item| vs::item_hash(salt, &item));
                // Never of one fetched live, whose fingerprint there is of no
                // value: a password that reads as what stands for one is not
                // the same change.
                if !stays_deleted && source.mode != SyncMode::JitMetadata && local_hash.as_deref() == Some(upstream_hash.as_str()) {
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
                    kept.tombstoned_at = kept.tombstoned_at.filter(|_| stays_deleted);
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
    // The source is as large as it was all the same: they count to the floor,
    // as do those not read, of which nothing is known.
    let kept = kept_of(keys, source)?;
    unread.extend(kept.unread.iter().map(|item| item.name.clone()));
    let mut synced = kept.items;
    // One of a vault the owner says is gone goes, however many they are, and
    // is no part of what the mass guard holds.
    // Never one the credential opens, whatever is said of it.
    let said_gone = |prov: &Provenance| {
        let id = vault_id_of(prov);
        let shut = match vaults_open {
            Some(open) => !open.contains(id),
            None => complete && vault_unlisted(prov, vaults_listed),
        };
        shut && !id.is_empty() && !seen.contains(&prov.external_id) && vaults_gone.is_some_and(|gone| gone.contains(id))
    };
    if complete && !allow_mass {
        let all_live = synced.iter().filter(|(_, prov)| !prov.tombstoned()).count() + kept.unread.iter().filter(|item| item.of_source).count();
        // By every vault the credential opens, where the pull tells: one it
        // opens and the scope leaves out is not lost, whatever its name.
        let lost = |prov: &Provenance| !seen.contains(&prov.external_id) && in_lost_vault(source, prov, vaults_open.or(vaults_listed)) && !said_gone(prov);
        done.lost_vaults = lost_vaults_of(synced.iter().map(|(_, prov)| prov).filter(|prov| lost(prov)));
        done.missing_vault = !done.lost_vaults.is_empty();
        synced.retain(|(_, prov)| !lost(prov));
        let open: Vec<&(String, Provenance)> = synced.iter().filter(|(_, prov)| !prov.tombstoned() && !said_gone(prov)).collect();
        let missing = open.iter().filter(|(_, prov)| !seen.contains(&prov.external_id)).count();
        if all_live >= MASS_TOMBSTONE_FLOOR && missing * 100 > open.len() * MASS_TOMBSTONE_SHARE {
            done.guarded = true;
        }
    } else if !complete && tells_lost(&source.status) {
        // Not whole, it finds none lost anew, nor any lost before mended but
        // by opening it: those it does not open are lost still.
        let lost = |prov: &Provenance| !seen.contains(&prov.external_id) && in_lost_vault(source, prov, vaults_open) && !said_gone(prov);
        done.lost_vaults = lost_vaults_of(synced.iter().map(|(_, prov)| prov).filter(|prov| lost(prov)));
        done.missing_vault = !done.lost_vaults.is_empty();
    }
    for (name, prov) in synced {
        let missing = !seen.contains(&prov.external_id);
        // Given another id upstream, it may be one that has no place here: left
        // as it is until that is told.
        if missing && unplaced.may_have(&prov) {
            continue;
        }
        let gone = missing && (complete && !done.guarded || said_gone(&prov));
        // One deleted here too, and in conflict over it, is told as gone there.
        if gone && may_go(&prov) {
            done.conflicts += u32::from(said_gone(&prov) && gone_now_in_conflict(&prov));
            gone_let_go(keys, source, &name, &prov, now, &mut done, &mut unread)?;
            continue;
        }
        // Not one whose delete here is owed still, and not known to be gone
        // there: what it owes goes with it, and the next pull would add it
        // again.
        let owes = !gone && owes_upstream(&prov);
        if !owes && past_grace(&prov, now) && keys.drop_secret(&name)? {
            done.pruned.push(name);
        }
    }
    done.left_unread = !unread.is_empty();
    unread.extend(owed_unread(keys, &source.id));
    done.unread = unread.len() as u32;
    Ok(done)
}

/// Whether an item kept as `prov` has something its manager is owed still, or
/// its owner is to settle.
fn owes_upstream(prov: &Provenance) -> bool {
    matches!(prov.sync_state, SyncState::Pending | SyncState::Failed | SyncState::Conflict)
}

/// Whether an item kept as `prov` was tombstoned longer ago than it is kept.
fn past_grace(prov: &Provenance, now: Millis) -> bool {
    prov.tombstoned_at.is_some_and(|at| now.saturating_sub(at) >= v::VAULT_TOMBSTONE_GRACE_MS)
}

/// Lets go of `source`'s items past their grace, with no pull of it: those
/// [`reconcile`] would, but for one still owed, which only a pull tells is
/// gone. While an item of a manager that [`gives_new_ids`] is not read, none
/// goes: which of them a pull would hold back ([`Unplaced`]) is not known.
/// The names let go, added to `pruned` as each goes.
fn past_grace_let_go(keys: &Keys, source: &VaultSource, now: Millis, pruned: &mut Vec<String>) -> Result<(), String> {
    let kept = kept_of(keys, source)?;
    if gives_new_ids(source) && !kept.unread.is_empty() {
        return Ok(());
    }
    for (name, prov) in kept.items {
        if past_grace(&prov, now) && !owes_upstream(&prov) && keys.drop_secret(&name)? {
            pruned.push(name);
        }
    }
    Ok(())
}

/// Those of source `id`'s items `names` deleted already: here, which its
/// manager is still owed, or upstream. No use of them is allowed, and the
/// owner let them go: never made his own with the rest, whose names and
/// values they would come back under. Told by what is noted of each, never by
/// its value, so a Vault password that locks one is no matter. Refused where
/// any of it is not read: "not read" is never "not deleted".
fn deleted_already(keys: &Keys, id: &str, names: &[String]) -> Result<HashSet<String>, String> {
    // Owed still, though a pull may have found the item again since its
    // delete was given up on, and marked it deleted no more.
    let owed: HashSet<String> = keys.try_writebacks(id)?.into_iter().filter(|queued| queued.op == "delete").map(|queued| queued.name).collect();
    let mut deleted = HashSet::new();
    for name in names {
        if owed.contains(name) || keys.try_tombstoned(name).map_err(|why| format!("whether `{name}` was deleted already could not be read: {why}"))? {
            deleted.insert(name.clone());
        }
    }
    Ok(deleted)
}

/// What became of a source's items as it was let go.
struct LetGo {
    /// Those that went, whose policies are to go too.
    dropped: Vec<String>,
    /// How many could not be let go, nor made the owner's own.
    left: u32,
}

/// Lets go of all that is kept here of source `id`, which the record has no
/// more: its items `names`, its write-backs (once none of its items is left),
/// and its key. Those its `disposition` keeps are the owner's own from now
/// on: no source, never synced, read only no more. Under its run,
/// [`names_held`] and [`WayIn::vault_writing`], which the caller holds. No
/// value is opened.
fn source_let_go(keys: &Keys, id: &str, names: &[String], disposition: &Disposition) -> LetGo {
    let mut done = LetGo { dropped: Vec::new(), left: 0 };
    let going = disposition.going(names);
    // One that would not go is told, and the rest go all the same.
    for name in names {
        let gone = if going.contains(name.as_str()) { keys.drop_secret(name) } else { keys.set_provenance(name, &Provenance::default()).map(|_| false) };
        match gone {
            Ok(true) => done.dropped.push(name.clone()),
            Ok(false) => {}
            Err(why) => {
                eprintln!("pill-hub: `{name}` was not let go with its source: {why}");
                done.left += 1;
            }
        }
    }
    failed_runs().remove(id);
    // What becomes of them stays noted while one is still the source's, and
    // so do the write-backs, which alone may say one was deleted here
    // ([`deleted_already`]): the next start's sweep does with it as the owner
    // said.
    if done.left == 0 {
        if let Err(why) = keys.drop_writebacks(id) {
            eprintln!("pill-hub: the write-backs owed to source `{id}` were not let go with it: {why}");
        }
        if let Err(why) = keys.note_disposition(id, None) {
            eprintln!("pill-hub: source `{id}` was let go, and is still noted as being: {why}");
        }
        let _ = keys.may_hold_values(id);
    }
    if let Err(why) = keys.drop_secret(&v::source_secret_name(id)) {
        eprintln!("pill-hub: the key of source `{id}` was not let go with it: {why}");
    }
    done
}

/// What is sealed for a normalized item: its value, or for a JIT source
/// its metadata alone (a marker no use opens).
fn sealed_for_mode(source: &VaultSource, normal: &Normal) -> Zeroizing<String> {
    match source.mode {
        SyncMode::Mirror => normal.sealed.clone(),
        SyncMode::JitMetadata => Zeroizing::new(JIT_SEALED.to_owned()),
    }
}

/// A source's counts now, as its status tells them. One that cannot be read
/// is counted among its items where it is known to be this source's, as the
/// vault's list has it.
pub(crate) fn counts(keys: &Keys, source_id: &str) -> (u32, u32, u32, u32) {
    let SyncedItems { items, unread } = keys.try_synced_items(source_id).unwrap_or_default();
    let live = (items.iter().filter(|(_, prov)| !prov.tombstoned()).count() + unread.iter().filter(|item| item.of_source).count()) as u32;
    let conflicts = items.iter().filter(|(_, prov)| prov.sync_state == SyncState::Conflict).count() as u32;
    let failed: HashSet<&str> = items.iter().filter(|(_, prov)| prov.sync_state == SyncState::Failed).map(|(name, _)| name.as_str()).collect();
    let owed = keys.writebacks_owed(source_id).unwrap_or_default();
    // Given up on, its item not marked so: it could not be read then.
    let unmarked = owed.items.iter().filter(|queued| !failed.contains(queued.name.as_str()) && given_up(keys, queued)).count();
    // One not read is owed all the same.
    (live, conflicts, (owed.items.len() + owed.unread.len()) as u32, (failed.len() + unmarked) as u32)
}

/// The names of what `source_id` is owed that could not be read, each said:
/// nothing sends one until it is read, or its item is changed or deleted again.
fn owed_unread(keys: &Keys, source_id: &str) -> Vec<String> {
    match keys.writebacks_owed(source_id) {
        Ok(owed) => {
            for name in &owed.unread {
                eprintln!("pill-hub: the write-back of `{name}` owed to source `{source_id}` could not be read, and is still owed");
            }
            owed.unread
        }
        Err(why) => {
            eprintln!("pill-hub: the write-backs owed to source `{source_id}` could not be read: {why}");
            vec!["(what is owed)".to_owned()]
        }
    }
}

/// Whether a write-back owed was given up on: its item is marked failed, or
/// its tries are used up and the item could not be marked, as it could not be
/// read. One in conflict is the owner's to settle instead.
fn given_up(keys: &Keys, queued: &QueuedWriteback) -> bool {
    let tried_out = queued.attempts >= WRITEBACK_TRIES_MOST;
    match keys.try_provenance(&queued.name) {
        Ok(Some(prov)) => prov.sync_state == SyncState::Failed || (tried_out && prov.sync_state == SyncState::Pending),
        Ok(None) => false,
        Err(_) => tried_out,
    }
}

/// Marks failed each item whose write-back was given up on while it could not
/// be read, now that it is: the owner may then let its change go
/// (`vault.conflict_resolve`), as any other's. Under the source's run and
/// [`WayIn::vault_writing`], which the caller holds.
fn mark_given_up(keys: &Keys, source_id: &str) {
    for queued in keys.writebacks(source_id).iter().filter(|queued| queued.attempts >= WRITEBACK_TRIES_MOST) {
        if let Ok(Some(mut prov)) = keys.try_provenance(&queued.name) {
            if prov.sync_state == SyncState::Pending {
                prov.sync_state = SyncState::Failed;
                let _ = keys.set_provenance(&queued.name, &prov);
            }
        }
    }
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
    /// The hub is being copied for its move, or has moved: the run stopped
    /// there, and kept nothing more ([`WayIn::vault_writing`]).
    pub moving: Option<Rejected>,
}

impl WayIn {
    /// The owner's source commands (`vault.source_*`,
    /// `vault.conflict_resolve`, `vault.item_retake`), owner-only checked first.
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
        // with no such key, a locked edit stays owed. But one that lets go of
        // what it would else keep is such a change.
        let (token, needed) = match &mut envelope.command {
            Command::VaultSourceAdd(add) => (add.settings_token.take(), true),
            Command::VaultSourceUpdate(update) => (update.settings_token.take(), true),
            Command::VaultSourceDelete(delete) => (delete.settings_token.take(), true),
            Command::VaultConflictResolve(resolve) => (resolve.settings_token.take(), true),
            Command::VaultItemRetake(retake) => (retake.settings_token.take(), true),
            Command::VaultSourceSync(sync) => (sync.settings_token.take(), sync.allow_mass || !sync.gone_vaults.is_empty()),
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
            Command::VaultSourceUpdate(update) => self.vault_source_update(envelope, update, credential, key).await,
            Command::VaultSourceDelete(delete) => self.vault_source_delete(envelope, delete, key).await,
            Command::VaultSourceSync(sync) => self.vault_source_sync(sync, key.as_deref()).await,
            Command::VaultConflictResolve(resolve) => self.vault_conflict_resolve(resolve, key.as_deref()).await,
            Command::VaultItemRetake(retake) => self.vault_item_retake(retake).await,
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
                for node in self.pool_online(source).await.map_err(|_| NotRun::new(STORE_FAILED))? {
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
        // In a task of its own, as a delete is: the record finishes an add
        // whose caller has gone, and its key is held until it has.
        let Some(way) = self.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
        let envelope = Envelope::new(envelope.id, envelope.actor, Command::VaultSourceAdd(add));
        tokio::spawn(async move { way.vault_source_taken_in(envelope, id, credential).await })
            .await
            .unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the password manager's adding was cut short: {err}") }))
    }

    /// What [`WayIn::vault_source_add`] keeps: the key of source `id`, then
    /// its row.
    async fn vault_source_taken_in(&self, envelope: Envelope, id: String, credential: Option<Zeroizing<String>>) -> Result<Applied, Rejected> {
        // Its run, from before its key is kept until the record has it: the
        // vault's guard is shared, and alone would let the start's sweep take
        // the key for one whose source is gone
        // ([`WayIn::vault_orphans_swept`]).
        let _held = Running::wait(&id).await?;
        // Until the record has the source, or its key is let go again.
        let _writing = self.vault_writing().await?;
        seal_source(&self.keys, &id, credential.as_deref().map(|c| c.as_str()), self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the source's key could not be kept: {error}") })?;
        drop(credential);
        let applied = self.apply_now(envelope).await;
        // Refused, as one sent again under its command's id is, or answered
        // as before: the record has no source under this id.
        if !applied.as_ref().is_ok_and(|done| !done.replayed) {
            let _ = self.keys.drop_secret(&v::source_secret_name(&id));
        }
        let applied = applied?;
        if !applied.replayed {
            eprintln!("pill-hub: the owner connected a password manager as `{id}`");
        }
        Ok(applied)
    }

    /// `vault.source_update`, in a task of its own, as an add and a delete are:
    /// past the record's word, what is kept of a source changed to live fetch
    /// goes whether or not anyone still waits. `key`: the vault's, of the
    /// screen it is changed on.
    async fn vault_source_update(&self, envelope: Envelope, update: v::VaultSourceUpdate, credential: Option<Zeroizing<String>>, key: Option<Arc<VaultSecretKey>>) -> Result<Applied, Rejected> {
        let Some(way) = self.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
        tokio::spawn(async move { way.vault_source_changed(envelope, update, credential, key.as_deref()).await })
            .await
            .unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the password manager's change was cut short: {err}") }))
    }

    /// What [`WayIn::vault_source_update`] does.
    async fn vault_source_changed(&self, envelope: Envelope, mut update: v::VaultSourceUpdate, credential: Option<Zeroizing<String>>, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let mut source = self.vault_source(&update.id).await?;
        // One change of its credential at a time, and never beside a run of
        // it or its delete, from before it is written until it stands or is
        // put back: what is put back is then what the record has, and none
        // is kept for a source let go meanwhile.
        // One changed to live fetch lets its values go beside no run either,
        // which would seal them again.
        let to_live = update.mode == Some(SyncMode::JitMetadata);
        let to_mirror = update.mode == Some(SyncMode::Mirror);
        let mut held = None;
        if credential.is_some() || to_live {
            held = Some(Running::wait(&source.id).await?);
            source = self.vault_source(&source.id).await?;
        }
        // Mirrored until now, it may keep values, whatever a run under way as
        // it was last changed to that noted of it since.
        if to_live && source.mode == SyncMode::Mirror {
            looked_through_again(&self.keys, &source.id);
        }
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
        // Until the record has the change, or the key before it is put back.
        let mut sealed = None;
        if let Some(credential) = &credential {
            let writing = self.vault_writing().await?;
            let before = seal_source(&self.keys, &source.id, Some(credential.as_str()), self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the source's key could not be kept: {error}") })?;
            sealed = Some((before, writing));
            update.has_credential = Some(true);
        }
        update.credential = None;
        drop(credential);
        // Read only follows the direction at once on every item it synced.
        let direction = update.direction;
        let applied = self.apply_now(Envelope::new(envelope.id.clone(), envelope.actor.clone(), Command::VaultSourceUpdate(update))).await;
        // Refused, or told again: one taken before has what was kept then, or
        // since.
        if let (false, Some((before, _))) = (applied.as_ref().is_ok_and(|done| !done.replayed), &sealed) {
            self.put_back(&v::source_secret_name(&source.id), before);
        }
        // Before a run of it is waited for, which writes too.
        drop(sealed);
        let applied = applied?;
        // Mirrored, it keeps values again. A run under way is not waited for:
        // the next is by the source as it is now. Told again, it changed
        // nothing: the source may be fetched live since.
        if to_mirror && !applied.replayed {
            looked_through_again(&self.keys, &source.id);
        }
        // A new direction is told on each item, which a run under way writes
        // too: that alone waits for it, the record having the change already.
        if direction.is_some() || to_live {
            let _held = match held {
                Some(held) => held,
                None => Running::wait(&source.id).await?,
            };
            // As it is once any run of it ended, which may have found its
            // vault read alone.
            let source = self.vault_source(&source.id).await?;
            // The change is the record's by now: where a move began since,
            // the next pull says it of each item.
            if direction.is_some() {
                if let Ok(_writing) = self.vault_writing().await {
                    for (name, mut prov) in self.keys.synced_items(&source.id) {
                        prov.read_only = source.direction == SyncDirection::PullOnly || reads_alone(&source);
                        let _ = self.keys.set_provenance(&name, &prov);
                    }
                }
            }
            // At once, not at its next pull, which may be long in coming (a
            // manual source, a machine away). Refused as the hub moves, the
            // values go at a later tick ([`WayIn::live_values_swept`]).
            if source.mode == SyncMode::JitMetadata {
                let _ = self.live_values_let_go(&source, key).await;
                self.let_go_swept(true).await;
            } else {
                // Once more: the run waited for may have noted it holds none.
                looked_through_again(&self.keys, &source.id);
                if direction.is_some() {
                    let _ = self.let_stale_writebacks_go(&source).await;
                }
            }
        }
        Ok(applied)
    }

    /// `vault.source_delete`, in a task of its own, which a dropped line does
    /// not end: the record finishes a delete whose caller has gone, and a
    /// source it no longer has cannot be deleted again, so the source's key,
    /// items and write-backs are let go here whether or not anyone still
    /// waits.
    async fn vault_source_delete(&self, envelope: Envelope, delete: v::VaultSourceDelete, key: Option<Arc<VaultSecretKey>>) -> Result<Applied, Rejected> {
        let Some(way) = self.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
        tokio::spawn(async move { way.vault_source_let_go(envelope, delete, key.as_deref()).await })
            .await
            .unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the password manager's delete was cut short: {err}") }))
    }

    /// What [`WayIn::vault_source_delete`] does. Run to its end, never
    /// dropped on the way: past the record's word, nothing else would let go
    /// of what is kept here.
    async fn vault_source_let_go(&self, envelope: Envelope, delete: v::VaultSourceDelete, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let source = self.vault_source(&delete.id).await?;
        // Never beside a run of it: one in flight would put its items back.
        let _held = Running::wait(&source.id).await?;
        // Let go meanwhile by another delete: what that one said of its items
        // stands, for those it left to the next start too.
        let source = self.vault_source(&source.id).await?;
        // Until the policies of the items that go are gone too.
        let _names = names_held(&self.keys, [source.provider].into()).await;
        // From before the record lets it go until all it kept here is gone
        // too: a move that begins in between waits, and copies both or, the
        // record refusing it, neither.
        let writing = self.vault_writing().await?;
        // One deleted already goes, kept or not. Which of the others keep a
        // value here is told by opening each: one still locked (the password
        // set, or its vault's key changed, since this began) lets nothing go.
        // Told once, before any goes: a key changed in the middle is never
        // taken for an item with a value of its own.
        let unread = |error| Rejected::Failed { error };
        let names = self.keys.synced_names(&source.id).map_err(unread)?;
        let mut disposition = if delete.keep_items { Disposition::Keep { valueless: Vec::new() } } else { Disposition::Drop };
        if let Disposition::Keep { valueless } = &mut disposition {
            let deleted = deleted_already(&self.keys, &source.id, &names).map_err(|why| {
                eprintln!("pill-hub: source `{}` was not disconnected, its items kept: {why}", source.id);
                // Never `Failed`: that is sent as the store's fault, its words
                // behind a prefix the app would not know them by.
                Rejected::conflict(v::KEEP_LOGINS_UNREAD)
            })?;
            for name in &names {
                if deleted.contains(name) {
                    valueless.push(name.clone());
                    continue;
                }
                let found = self.keys.secret_for_upkeep(name, key);
                if found.as_ref().is_err_and(|why| is_vault_locked_err(why)) {
                    return Err(Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED));
                }
                if found.ok().flatten().is_some_and(|text| crate::vault::is_jit(&text)) {
                    valueless.push(name.clone());
                }
            }
        }
        // Before the record's word, which does not say it: a hub that stops
        // past it does the rest at its next start, as the owner said here
        // ([`WayIn::vault_orphans_swept`]). It stays where the record's
        // answer is a refusal: one cut short may be done all the same, and of
        // a source still there it says nothing.
        self.keys.note_disposition(&source.id, Some(&disposition)).map_err(unread)?;
        // The record first: refused, nothing kept here is let go.
        let (actor, id) = (envelope.actor.clone(), envelope.id.clone());
        let mut applied = self.apply_now(envelope).await?;
        let LetGo { dropped, left } = source_let_go(&self.keys, &source.id, &names, &disposition);
        // Each policy is a write of the record's own, which a move is not
        // held up for: one it refuses stays, for an item that is gone.
        drop(writing);
        self.let_go_swept(true).await;
        self.clear_policies_of(&actor, &id, &dropped).await;
        eprintln!("pill-hub: the owner disconnected password manager source `{}` ({} item(s) let go)", source.id, dropped.len());
        if left > 0 && delete.keep_items {
            return Err(Rejected::Failed { error: format!("the password manager is disconnected, but {left} of its items could not be made your own: the hub tries again when it next starts") });
        }
        if left > 0 {
            return Err(Rejected::Failed { error: format!("the password manager is disconnected, but {left} of its items could not be let go: the hub tries again when it next starts") });
        }
        if let Output::VaultSourceDeleted { items_dropped, .. } = &mut applied.output {
            *items_dropped = dropped.len() as u32;
        }
        Ok(applied)
    }

    /// The policies of `names` let go with their items, as `actor` (best
    /// effort): only those that have one, each by a command of its own under
    /// `id`. One left is let go before its name is taken again
    /// ([`WayIn::left_policies_dropped`]).
    async fn clear_policies_of(&self, actor: &Actor, id: &str, names: &[String]) {
        if names.is_empty() {
            return;
        }
        // Not read, each is asked for: to clear none that is there is nothing.
        let kept = self.policy_names().await.ok();
        for name in names.iter().filter(|name| kept.as_ref().is_none_or(|kept| kept.contains(*name))) {
            if let Err(err) = self.policy_cleared(actor, id, name).await {
                eprintln!("pill-hub: `{name}` was let go, but its vault policy was not: {err:?}");
            }
        }
    }

    /// The names a policy is kept under.
    async fn policy_names(&self) -> Result<HashSet<String>, Rejected> {
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        Ok(ws.map(|ws| ws.vault_policies).unwrap_or_default().into_iter().map(|policy| policy.secret).collect())
    }

    /// Lets go of the policies of `names`, as the workspace's owner: all of
    /// them, or refused at the first that would not go.
    async fn policies_dropped(&self, names: &[String]) -> Result<(), Rejected> {
        if names.is_empty() {
            return Ok(());
        }
        let owner = self.an_owner().await.and_then(|owner| owner.ok_or_else(|| "the workspace has no owner".to_owned())).map_err(|error| Rejected::Failed { error })?;
        let id = format!("vault-left:{}", self.fresh_ulid());
        for name in names {
            self.policy_cleared(&owner, &id, name).await?;
        }
        Ok(())
    }

    /// The policy of `name` let go, as `actor`, by a command of its own under
    /// `id`. That id is kept in the record's history, and never says the
    /// item's name, which the Vault password may lock.
    async fn policy_cleared(&self, actor: &Actor, id: &str, name: &str) -> Result<(), Rejected> {
        let clear = Command::SecretSetPolicy(v::VaultPolicy { secret: name.to_owned(), clear: true, ..Default::default() });
        self.apply_now(Envelope::new(format!("{id}:policy:{}", self.fresh_ulid()), actor.clone(), clear)).await.map(drop)
    }

    /// Lets go of every policy under `provider`'s names with no item kept
    /// there: one an item gone before left behind (its clearing refused by a
    /// move, or cut short as the hub stopped). A new item is given its
    /// namesake's name, and never what was granted of that one. Before a pull
    /// is reconciled, under the same [`names_held`]: refused, none of the pull
    /// is kept. An item kept, gone upstream or not, keeps its own.
    async fn left_policies_dropped(&self, provider: v::VaultProvider) -> Result<(), Rejected> {
        let mut left: Vec<String> = self.policy_names().await?.into_iter().filter(|name| v::VaultProvider::of_name(name) == Some(provider)).collect();
        if left.is_empty() {
            return Ok(());
        }
        let kept: HashSet<String> = self.keys.secret_names_under(&format!("{}/", provider.key_prefix())).map_err(|error| Rejected::Failed { error })?.into_iter().collect();
        left.retain(|name| !kept.contains(name));
        self.policies_dropped(&left).await?;
        if !left.is_empty() {
            eprintln!("pill-hub: let go of {} policy(ies) left by synced items gone before", left.len());
        }
        Ok(())
    }

    /// Whether the record is read, and has no source `id`. One with no
    /// workspace at all says nothing of its sources.
    async fn source_is_gone(&self, id: &str) -> bool {
        match self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await {
            Ok(Some(ws)) => ws.vault_sources.iter().all(|source| source.id != id),
            Ok(None) => false,
            Err(why) => {
                eprintln!("pill-hub: whether source `{id}` is gone was not read: {why}");
                false
            }
        }
    }

    /// What a hub that stopped between the record's word that a source is let
    /// go and the end of it left in `keys.db`: its key, items and write-backs,
    /// let go now as [`WayIn::vault_source_delete`] would have. Nobody can ask
    /// for it again, as the record has no such source, and its key is never
    /// listed. At the hub's start; run again, it finds nothing.
    ///
    /// Its items go only where the owner said so. Where nobody noted what
    /// becomes of them (a hub from before it was noted let the source go) they
    /// may be ones he keeps, and are made his own, but for those seen to have
    /// no value here. One deleted already goes, whatever was noted
    /// ([`deleted_already`]).
    ///
    /// Each under its source's run, its items' [`names_held`] and the vault's
    /// guard, the record asked again under them: one being added holds its run
    /// until the record has it. Nothing a Vault password locks is opened, nor
    /// needs to be: such an item goes, or is made his own, as it is. A hub
    /// being moved, or that has, lets go of nothing.
    pub(crate) async fn vault_orphans_swept(&self) {
        let ids = match self.keys.vault_source_ids() {
            Ok(ids) => ids,
            Err(why) => return eprintln!("pill-hub: what is left of disconnected password managers was not read: {why}"),
        };
        for id in ids {
            // Told first, so no live one's run is waited for.
            if !self.source_is_gone(&id).await {
                continue;
            }
            let Ok(_held) = Running::wait(&id).await else { continue };
            // Its run held and its source gone, nothing adds to these: whose
            // names to hold.
            let unread = |why: String| eprintln!("pill-hub: what is left of disconnected source `{id}` was not read, and stays: {why}");
            let providers = match self.keys.synced_names(&id) {
                Ok(names) => names.iter().filter_map(|name| v::VaultProvider::of_name(name)).collect(),
                Err(why) => {
                    unread(why);
                    continue;
                }
            };
            let _names = names_held(&self.keys, providers).await;
            if !self.source_is_gone(&id).await {
                continue;
            }
            // Read again under them: one the owner deleted as this waited may
            // be another source's by now.
            let (names, disposition) = match self.keys.synced_names(&id).and_then(|names| self.orphans_disposition(&id, &names).map(|disposition| (names, disposition))) {
                Ok(read) => read,
                Err(why) => {
                    unread(why);
                    continue;
                }
            };
            // The policies first, while their items still hold the names: one
            // that would not go keeps its source's items for the next start.
            let going = disposition.going(&names);
            let cleared = if going.is_empty() {
                Ok(())
            } else {
                match self.policy_names().await {
                    Ok(kept) => self.policies_dropped(&kept.into_iter().filter(|name| going.contains(name.as_str())).collect::<Vec<_>>()).await,
                    Err(why) => Err(why),
                }
            };
            if let Err(why) = cleared {
                // A move that began since, called off by now or not: the next
                // source's would be refused as well.
                if crate::record::is_frozen_out(&why) || self.vault_password_settable().is_err() {
                    return;
                }
                eprintln!("pill-hub: what is left of disconnected source `{id}` stays, as a policy of its items was not let go: {why}");
                continue;
            }
            let Ok(writing) = self.vault_writing().await else { return };
            if !self.source_is_gone(&id).await {
                continue;
            }
            let LetGo { dropped, left } = source_let_go(&self.keys, &id, &names, &disposition);
            drop(writing);
            let own = names.len() - dropped.len() - left as usize;
            eprintln!("pill-hub: let go of what was left of disconnected password manager source `{id}` ({} item(s), {own} now the owner's own, {left} not)", dropped.len());
        }
    }

    /// What becomes of the items `names` of source `id`, which the record has
    /// no more ([`WayIn::vault_orphans_swept`]): what was noted, or, nobody
    /// having said, all kept but those seen to be fetched live, with no value
    /// here. One that does not open is not known to be: it is kept. One
    /// deleted already goes, and is not opened.
    fn orphans_disposition(&self, id: &str, names: &[String]) -> Result<Disposition, String> {
        let noted = self.keys.disposition(id)?;
        let unsaid = noted.is_none();
        let mut disposition = noted.unwrap_or(Disposition::Keep { valueless: Vec::new() });
        if let Disposition::Keep { valueless } = &mut disposition {
            let deleted = deleted_already(&self.keys, id, names)?;
            if unsaid {
                let fetched_live = |name: &&String| !deleted.contains(*name) && self.keys.try_secret_raw(name).is_ok_and(|found| found.is_some_and(|(text, _)| crate::vault::is_jit(&Zeroizing::new(text))));
                valueless.extend(names.iter().filter(fetched_live).cloned());
            }
            valueless.extend(deleted);
        }
        Ok(disposition)
    }

    async fn vault_source_sync(&self, sync: v::VaultSourceSync, key: Option<&VaultSecretKey>) -> Result<Applied, Rejected> {
        let mut source = self.vault_source(&sync.id).await?;
        if let Some(why) = self.withheld_reason(source.provider) {
            return Err(Rejected::invalid(why));
        }
        if sync.gone_vaults.len() > v::LOST_VAULTS_MOST {
            return Err(Rejected::invalid(format!("at most {} vaults are said to be gone at once", v::LOST_VAULTS_MOST)));
        }
        // None named by an empty id: it would be every vault with none.
        let gone: BTreeSet<String> = sync.gone_vaults.iter().map(|id| id.trim().to_owned()).filter(|id| !id.is_empty()).collect();
        // What the owner said of them is not lost to a run under way, which
        // knows nothing of it: this one waits, then takes the source as that
        // one, or an edit made with this, left it.
        let mut held = None;
        if !gone.is_empty() {
            held = Some(Running::wait(&source.id).await?);
            source = self.vault_source(&source.id).await?;
        }
        let report = self.run_source_without(&source, sync.mode, Asked::Owner { allow_mass: sync.allow_mass }, key, &gone, held).await;
        if let Some(refused) = report.moving {
            return Err(refused);
        }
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
        let unsynced = || Rejected::invalid(format!("`{name}` is no synced item"));
        let prov = self.synced_as(&name)?.ok_or_else(unsynced)?;
        let mut source = self.vault_source(&prov.source_id).await?;
        // What a write-back of it was last refused with, let go with it, and
        // what all of the source's were.
        let mut let_go = None;
        let mut told = BTreeSet::new();
        let mode = {
            // Settled under the source's run lock: never beside a sync.
            let _held = Running::wait(&source.id).await?;
            // The source and the item as they are by then: disconnected
            // meanwhile, its items kept, one is no source's any more, and is
            // never given back to it.
            source = self.vault_source(&source.id).await?;
            let _writing = self.vault_writing().await?;
            // Let go of as this waited, there is nothing left to settle.
            let prov = self.synced_as(&name)?.filter(|now| now.source_id == source.id).ok_or_else(|| Rejected::invalid(format!("`{name}` is no item of this source any more")))?;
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
                    let_go = self.keys.try_writeback_of(&source.id, &name).ok().flatten().and_then(|queued| queued.last_error);
                    told = told_by_writebacks(&self.keys, &source.id);
                    if settled_as(&self.keys, &source, &name, &kept, self.clock.now()).map_err(|error| Rejected::Failed { error })? {
                        scrubbed(&self.keys, &source);
                    }
                    self.keys.writeback_done(&source.id, &name).map_err(|error| Rejected::Failed { error })?;
                    None
                }
                // Its value goes here, not with the pull after, which may not
                // run; and nothing of it need be read for that.
                v::ConflictResolution::KeepUpstream if source.mode == SyncMode::JitMetadata => {
                    let kept = Provenance { synced_hash: None, sync_state: SyncState::Synced, tombstoned_at: None, ..prov.clone() };
                    if settled_as(&self.keys, &source, &name, &kept, self.clock.now()).map_err(|error| Rejected::Failed { error })? {
                        scrubbed(&self.keys, &source);
                    }
                    self.keys.writeback_done(&source.id, &name).map_err(|error| Rejected::Failed { error })?;
                    Some(v::SyncRunMode::Pull)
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
                        Err(error) if is_unread_err(&error) => return Err(Rejected::Failed { error }),
                        // Read, and does not open: asked again, it is no
                        // different.
                        Err(why) => return Err(Rejected::invalid(why)),
                    };
                    let typed = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.unwrap_or_default();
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
                    // Written over upstream's revision as last seen (noted
                    // when the conflict was found); one deleted upstream is
                    // made again.
                    let mut kept = prov.clone();
                    kept.sync_state = SyncState::Pending;
                    // Deleted here, its delete met by a change upstream: the
                    // owner has it again, whether or not the push goes
                    // through.
                    kept.tombstoned_at = None;
                    // Never owed unread: what is sent of it is told by what it
                    // is, and nothing can be asked of one locked.
                    let local = self.keys.secret_for_upkeep(&name, key).map_err(upkeep_refused)?.ok_or_else(unsynced)?;
                    if crate::vault::is_jit(&local) {
                        return Err(Rejected::invalid(format!("`{name}` is fetched live from {}: no value of it is kept here to push; keep upstream's", source.provider.label())));
                    }
                    let typed = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.unwrap_or_default();
                    let local = item_of(&local, &prov.external_id, &typed).ok_or_else(|| Rejected::invalid(format!("what is kept as `{name}` is no login to push; keep upstream's")))?;
                    let opened = open_source(&self.keys, &source.id).map_err(Rejected::invalid)?;
                    // Sent whole, but for what Pill does not have whole
                    // ([`as_sent`]), where upstream has none of it, where it
                    // was deleted here, and where an edit made here was undone
                    // since: as it was at its last sync, it would be sent as
                    // no change at all, and the next pull would write
                    // upstream's over it. A delete is told by the one owed, as
                    // a pull since has cleared `tombstoned_at`; none owed is
                    // taken for one, and one not read is refused.
                    let deleted_here = self
                        .keys
                        .try_writeback_of(&source.id, &name)
                        .map_err(|why| Rejected::Failed { error: format!("what is owed for `{name}` could not be read, so it is not pushed: {why}") })?
                        .is_none_or(|queued| queued.op != "upsert");
                    // One owed whole before, and in conflict again, is told
                    // anew: upstream's label may be another by now.
                    if gone_upstream || deleted_here || !all_noted(kept.field_hashes.as_deref()) || changed_fields(&opened.salt, &local, kept.field_hashes.as_deref()).is_empty() {
                        kept.field_hashes = if gone_upstream { None } else { noted_as_whole(&opened.salt, &local, &prov) };
                    }
                    // The owner was shown upstream's urls, and chose these over
                    // them: one added there since the last sync goes too.
                    kept.field_hashes = without_urls_given(kept.field_hashes.as_deref());
                    // One its manager would refuse is refused now, the
                    // conflict left as it is, never owed only to fail: asked
                    // of the very fields that will be sent, still in conflict.
                    let (local, fields) = as_sent(&opened.salt, local, &kept).map_err(|error| Rejected::Failed { error })?;
                    let asked = Provenance { sync_state: SyncState::Conflict, ..kept.clone() };
                    manager_takes_fields(&source, &name, &asked, &opened.salt, &local, &local, &fields)?;
                    // Owed in place of that delete as it is there again, or
                    // neither: never there with its delete still to be sent.
                    if !self.keys.owe_upsert_as(&name, &kept, self.clock.now()).map_err(|error| Rejected::Failed { error })? {
                        return Err(unsynced());
                    }
                    Some(v::SyncRunMode::Push)
                }
            }
        };
        if let Some(mode) = mode {
            self.run_source(&source, mode, Asked::Owner { allow_mass: false }, key).await;
        } else {
            // No run follows to tell the source's error anew.
            let unwritten = failed_writeback_code(&self.keys, &source.id);
            let unread = keeps_unread(&self.keys, &source);
            let of = unread_of(unread, items_unread(&self.keys, &source));
            let none_owed = self.keys.writebacks_owed(&source.id).is_ok_and(|owed| owed.items.is_empty() && owed.unread.is_empty());
            self.note_status(&source, |status| {
                // Its own, or any write-back's once none is owed.
                let over = none_owed || let_go.is_some() && status.last_error_code == let_go;
                if over && is_push_error(status, &told, unread) {
                    told_or_cleared(status, told_beside(unwritten, of), self.clock.now());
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
        let prov = self.synced_as(&name)?.ok_or_else(|| Rejected::invalid(format!("`{name}` is in a password manager's namespace: its items are kept by their source's sync")))?;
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
        let typed = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.unwrap_or_default();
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
        // Let go of as this waited, it is not made again under a source that
        // has it no more.
        let prov = self.synced_as(&name)?.filter(|now| now.source_id == source.id).ok_or_else(|| Rejected::invalid(format!("`{name}` is no item of this source any more: it was not changed")))?;
        if prov.tombstoned() {
            return Err(Rejected::invalid(format!("`{name}` was deleted upstream: it is changed no more")));
        }
        // The source as that run left it: it may have found its vault read
        // alone, or the owner may have set it up anew meanwhile.
        let source = self.vault_source(&source.id).await?;
        if prov.read_only || source.direction != SyncDirection::TwoWay {
            return Err(Rejected::invalid(format!("`{name}` is synced pull only from {}: change it there", source.provider.label())));
        }
        if source.mode == SyncMode::JitMetadata {
            return Err(Rejected::invalid(format!("`{name}` is fetched live from {}: change it there", source.provider.label())));
        }
        self.manager_takes_change(&source, &name, prov.external_hash.is_some())?;
        // Its label left out: the one kept now, read under the lock, so a
        // rename a pull just took is never written back over (VS-1R3).
        if parsed.typed.label.is_none() {
            parsed.typed.label = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.and_then(|typed| typed.label);
        }
        // Its notes and TOTP key are never shown to the owner's client: left
        // out (or blank), the kept ones stay, and are owed upstream as
        // unchanged (VS-1R2). Read under the lock, so a pull's newer ones are
        // the ones kept, never written over upstream with older ones.
        let kept_raw = self.keys.secret_for_upkeep(&name, key).map_err(upkeep_refused)?;
        // Mirrored again and not pulled since: its notes and TOTP key are not
        // here to be kept, and would be blanked upstream.
        if kept_raw.as_deref().is_some_and(|text| crate::vault::is_jit(text)) {
            return Err(Rejected::invalid(format!("no value of `{name}` is kept here yet: sync {} first, then change it", source.provider.label())));
        }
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
            let typed = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.unwrap_or_default();
            let before = kept_raw.as_deref().and_then(|text| item_of(text, &prov.external_id, &typed));
            manager_takes_edit(&source, &name, &prov, &opened.salt, before.as_ref().unwrap_or(wanted), wanted)?;
        }
        let payload_hash = wanted.as_ref().map(|item| vs::item_hash(&opened.salt, item));
        let mut kept = prov.clone();
        if kept.sync_state != SyncState::Conflict {
            kept.sync_state = SyncState::Pending;
        }
        let now = self.clock.now();
        // The change and that it is owed, both or neither in a move's copy.
        let writing = self.vault_writing().await?;
        let version = self.keys.put_synced_secret(&name, &parsed.value, now, &parsed.typed, &kept).map_err(|error| Rejected::Failed { error })?;
        self.keys.queue_writeback(&source.id, &name, "upsert", payload_hash.as_deref(), now).map_err(|error| Rejected::Failed { error })?;
        drop(writing);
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

    /// Whether what is kept under `name` is an item of a source the record
    /// has. Refused where the store or the record is not read: "not read" is
    /// never "none". One noted as a source's, but not of which, is none's: no
    /// source could be asked to let go of it.
    pub(crate) async fn is_a_sources_item(&self, name: &str) -> Result<bool, Rejected> {
        match self.keys.try_source_of(name).map_err(|error| Rejected::Failed { error })? {
            ItemSource::Of(id) => Ok(self.vault_sources().await?.iter().any(|source| source.id == id)),
            ItemSource::Own | ItemSource::Unknown => Ok(false),
        }
    }

    /// A synced item deleted here (`secret.delete`): owed to its two-way
    /// source as a delete (unusable at once), refused on a pull-only one.
    /// None when it is no synced item; refused where that, or its source,
    /// could not be read: let go of here alone, the next pull would put it
    /// back.
    ///
    /// But for one not read that is no source's the record has
    /// ([`WayIn::is_a_sources_item`]): nothing else would ever let go of it,
    /// so it is let go of here alone. Where only its source's id is lost, its
    /// manager still has it, and the next pull may add it again as a new item,
    /// one that can be read.
    pub(crate) async fn vault_synced_delete(&self, name: &str) -> Option<Result<Output, Rejected>> {
        let prov = match self.synced_as(name) {
            Ok(prov) => prov?,
            Err(refused) => {
                return match self.is_a_sources_item(name).await {
                    Ok(false) => None,
                    Ok(true) => Some(Err(refused)),
                    Err(refused) => Some(Err(refused)),
                }
            }
        };
        let source = match self.vault_source(&prov.source_id).await {
            Ok(source) => source,
            Err(refused @ Rejected::Failed { .. }) => return Some(Err(refused)),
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
            Err(refused @ Rejected::Failed { .. }) => return Some(Err(refused)),
            Err(_) => return None,
        };
        let writing = match self.vault_writing().await {
            Ok(writing) => writing,
            Err(refused) => return Some(Err(refused)),
        };
        let now = self.clock.now();
        // Let go of as this waited, by this source: it is owed no delete of it.
        let mut kept = match self.synced_as(name) {
            Ok(kept) => kept.filter(|now| now.source_id == source.id)?,
            Err(refused) => return Some(Err(refused)),
        };
        if let Some(refused) = refused(&kept, &source) {
            return refused;
        }
        let owed = owes_upstream(&kept);
        kept.sync_state = SyncState::Pending;
        kept.tombstoned_at = Some(now);
        match self.keys.set_provenance(name, &kept) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => return Some(Err(Rejected::Failed { error })),
        }
        if let Err(error) = self.keys.queue_writeback(&source.id, name, "delete", None, now) {
            return Some(Err(Rejected::Failed { error }));
        }
        // Fetched live, an edit of it not sent yet, or in conflict, goes with
        // the delete, which needs no value.
        if owed && source.mode == SyncMode::JitMetadata {
            match settled_as(&self.keys, &source, name, &kept, now) {
                Ok(true) => drop(scrubbed(&self.keys, &source)),
                Ok(false) => {}
                Err(why) => self.live_value_left(&source, name, &why),
            }
        }
        drop(writing);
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
        self.run_source_without(source, mode, by, key, &BTreeSet::new(), None).await
    }

    /// [`Self::run_source`], the owner having said the manager's vaults
    /// `gone` (by id) are gone for good ([`PulledItems::vaults_gone`]). `held`:
    /// its run, where the caller has it already.
    async fn run_source_without(&self, source: &VaultSource, mode: v::SyncRunMode, by: Asked, key: Option<&VaultSecretKey>, gone: &BTreeSet<String>, held: Option<Running>) -> RunReport {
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
        let Some(_held) = held.or_else(|| Running::take(&source.id)) else {
            report.error = Some("already_running".into());
            return report;
        };
        // As it is set now, whole: its credential is opened below as it is
        // now, and goes with no older settings; fetched live since it was
        // read, no value of it is to be kept. Not known, it does not run: as
        // it was read, it may bring them back.
        let source = match self.vault_source(&source.id).await {
            Ok(now) => now,
            Err(why) => {
                // Disconnected since, its key went with it.
                let unread = matches!(why, Rejected::Failed { .. });
                report.error = Some(if unread { STORE_FAILED } else { "source_key_missing" }.into());
                return report;
            }
        };
        let source = &source;
        // Paused, halted or moved since it was read.
        if (source.paused || source.status.halted) && !asked {
            return report;
        }
        if misplaced(source.provider, source.locality) {
            report.error = Some(LOCALITY_MISMATCH.into());
            self.note_misplaced(source).await;
            return report;
        }
        // Whether or not its manager answers, or its key is there: what it
        // owes and never sends goes, then those kept from before a change to
        // live fetch let them go, or that a move or a stop cut short.
        if source.mode == SyncMode::JitMetadata {
            if let Err(refused) = self.live_values_let_go(source, key).await {
                report.moving = Some(refused);
                return report;
            }
        } else if self.keys.holds_no_value_but(&source.id).is_some() {
            // Mirrored since, by a change cut short before it noted so.
            looked_through_again(&self.keys, &source.id);
        }
        // Held for each step that writes what is kept, never while a manager
        // or a machine is waited for, which a move would wait for too. A step
        // refused ends the run, as the hub stopping there would.
        let writing = match self.vault_writing().await {
            Ok(writing) => writing,
            Err(refused) => {
                report.moving = Some(refused);
                return report;
            }
        };
        let opened = match open_source(&self.keys, &source.id) {
            Ok(opened) => opened,
            Err(_) => {
                drop(writing);
                report.error = Some("source_key_missing".into());
                self.note_error(source, "source_key_missing").await;
                return report;
            }
        };
        mark_given_up(&self.keys, &source.id);
        let now = self.clock.now();
        drop(writing);
        let pulls = matches!(mode, v::SyncRunMode::Pull | v::SyncRunMode::Both);
        // Never to a manager that writes nothing back, whose node may be an
        // older one that would still try.
        let writes_back = !writes_back_nowhere(source.provider, &source.settings, &source.node_settings);
        if !writes_back && source.mode != SyncMode::JitMetadata {
            if let Err(refused) = self.let_stale_writebacks_go(source).await {
                report.moving = Some(refused);
                return report;
            }
        }
        let pushes = matches!(mode, v::SyncRunMode::Push | v::SyncRunMode::Both) && source.direction == SyncDirection::TwoWay && writes_back;
        let mut ran_on: Option<Ran> = None;
        // The pull ran, but for items kept here that could not be read.
        let mut unread = false;
        let mut left_unread = false;
        if pulls {
            match self.pull_items(source, &opened).await {
                Ok(pulled) => {
                    ran_on = Some(pulled.ran.clone());
                    if pulled.truncated {
                        eprintln!("pill-hub: source `{}`'s pull was cut to its bound: nothing missing is taken as deleted", source.id);
                    }
                    // Until the policies of what it lets go are gone too.
                    let names = names_held(&self.keys, [source.provider].into()).await;
                    let kept = match self.left_policies_dropped(source.provider).await {
                        Ok(()) => match self.vault_writing().await {
                            Ok(_writing) => {
                                let done = reconcile(&self.keys, source, &PulledItems { salt: &opened.salt, items: &pulled.items, complete: pulled.complete, writeback: pulled.writeback, vaults_listed: pulled.vaults_listed.as_ref(), vaults_open: pulled.vaults_open.as_ref(), vaults_gone: Some(gone) }, allow_mass, key, now);
                                scrub_after(&self.keys, source, &done);
                                done
                            }
                            Err(refused) => {
                                report.moving = Some(refused);
                                return report;
                            }
                        },
                        // A move that began since, called off by now or not.
                        Err(refused) if crate::record::is_frozen_out(&refused) || self.vault_password_settable().is_err() => {
                            report.moving = Some(refused);
                            return report;
                        }
                        Err(why) => Err(format!("a policy left under one of its names was not let go: {why}")),
                    };
                    if let Ok(done) = &kept {
                        self.clear_policies_as_owner(&done.pruned).await;
                    }
                    drop(names);
                    match kept {
                        Ok(done) => {
                            let (guarded, missing_vault) = (done.guarded, done.missing_vault);
                            let lost_vaults = done.lost_vaults.clone();
                            unread = done.unread > 0 && !missing_vault && !guarded;
                            left_unread = unread && done.left_unread;
                            report.reconciled = done;
                            let node = match pulled.ran {
                                Ran::Node(node) => Some(node),
                                Ran::Hub => None,
                            };
                            let writeback = pulled.writeback;
                            // The pull ran, but a write-back given up on
                            // still says why, whatever was not read:
                            // `unread` tells that beside it.
                            let unwritten = failed_writeback_code(&self.keys, &source.id);
                            let items = left_unread || items_unread(&self.keys, source);
                            // What it took is kept whatever changed since: of
                            // what it tells, a halt alone is for how the
                            // source reached its manager then.
                            self.note_judged(&source.id, missing_vault.then_some(source.reach), |kept, status| {
                                status.last_pull_at = Some(now);
                                status.next_pull_at = kept.schedule.next_after(Some(now), now);
                                status.pull_behind_since = None;
                                status.missed_pulls = 0;
                                status.due_when_online = false;
                                status.consecutive_failures = 0;
                                // Nothing mends a lost vault but the owner.
                                status.halted = missing_vault;
                                status.lost_vaults = lost_vaults;
                                status.unread |= unread;
                                if missing_vault {
                                    status.last_error_code = Some(SHARE_NOT_FOUND.into());
                                    status.last_error_source = Some(VaultErrorSource::Pull);
                                    status.last_error_at = Some(now);
                                } else if guarded {
                                    status.last_error_code = Some("mass_tombstone_guard".into());
                                    status.last_error_source = Some(VaultErrorSource::Pull);
                                    status.last_error_at = Some(now);
                                } else {
                                    let told = told_beside(unwritten, unread_of(status.unread, items));
                                    told_or_cleared(status, told, now);
                                }
                                status.active_node = node;
                                status.supports_writeback = writeback;
                                true
                            })
                            .await;
                            if missing_vault {
                                // Nor is anything written back this run.
                                report.error = Some(SHARE_NOT_FOUND.into());
                            } else if guarded {
                                report.error = Some("mass_tombstone_guard".into());
                            } else if unread {
                                report.error = Some(STORE_FAILED.into());
                            }
                        }
                        Err(error) => {
                            eprintln!("pill-hub: source `{}`'s pull could not be kept: {error}", source.id);
                            report.error = Some(STORE_FAILED.into());
                            self.note_error(source, STORE_FAILED).await;
                        }
                    }
                }
                Err(refused) => {
                    report.error = Some(refused.status_code());
                    // Refused for another vault, what the owner said of these
                    // stands all the same: told he stopped them, they stop.
                    if let (Some(vs::SyncError::VaultsLost { open, .. }), false) = (&refused.1, gone.is_empty()) {
                        let settled = match self.vault_writing().await {
                            Ok(_writing) => {
                                let done = vaults_let_go(&self.keys, source, gone, open, now);
                                scrub_after(&self.keys, source, &done);
                                done
                            }
                            Err(refused) => {
                                report.moving = Some(refused);
                                return report;
                            }
                        };
                        match settled {
                            Ok(done) => report.reconciled = done,
                            Err(error) => {
                                eprintln!("pill-hub: what source `{}` keeps of a vault its owner says is gone was not all let go: {error}", source.id);
                                report.error = Some(STORE_FAILED.into());
                            }
                        }
                    }
                    if refused.0 == "machine_away" {
                        self.note_behind(source, now).await;
                    } else {
                        // Its fixed detail told; one only the owner can mend
                        // (a mode this machine cannot run) halts it rather
                        // than being tried again forever (VS-1R3 X4).
                        self.note_pull_refused(source, &refused).await;
                    }
                }
            }
        }
        // One item not read holds back no other's write-back.
        if pushes && (unread || report.error.as_deref().is_none_or(|code| code == "mass_tombstone_guard")) {
            self.push_writebacks(source, &Pushing { opened: &opened, ran: ran_on, asked, unread, left_unread, key }, &mut report).await;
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
                        Ok(Pulled { complete: batch.complete && !batch.truncated, truncated: batch.truncated, items: batch.items, writeback, vaults_listed: batch.vaults_listed, vaults_open: batch.vaults_open, not_kept: Some(batch.not_kept), ran: Ran::Hub })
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
                let pool = self.pool_online(source).await.map_err(|_| NotRun::new(STORE_FAILED))?;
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
                            let told_not_kept = batch.not_kept.is_some();
                            // Held to the same bounds here as on the node.
                            let held = vs::bounded_for(vs::PullBatch { items: std::mem::take(&mut batch.items), complete: batch.complete, truncated: batch.truncated, supports_writeback: Some(batch.supports_writeback), vaults_listed: None, vaults_open: None, not_kept: batch.not_kept.take().unwrap_or_default() }, source.mode);
                            return Ok(Pulled { complete: held.complete && !held.truncated, truncated: held.truncated, items: held.items, writeback: batch.supports_writeback, vaults_listed: held.vaults_listed, vaults_open: held.vaults_open, not_kept: told_not_kept.then_some(held.not_kept), ran: Ran::Node(node) });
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
            .map(|push| vs::PushRequest { source_id: source.id.clone(), op: push.op, item: push.item, base_revision: push.base, changed: push.changed, urls_given: push.given, secrets: opened.secrets(), settings: settings.clone() })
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
        let mut pool = self.pool_online(source).await.map_err(|_| NotRun::new(STORE_FAILED))?;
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
            urls_given: push.given,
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
    /// Refused, with nothing let go, only as the hub moves.
    ///
    /// So goes what was left behind, of an item that is as upstream has it, gone
    /// there, kept no more, or another source's by now.
    ///
    /// What is owed but cannot be read goes the same way: nothing would send it
    /// once it is, and no change or delete, which this source takes no more,
    /// would ever replace it. Not that of an item in conflict, which goes as
    /// the owner settles it, nor of one not read itself, whose state is not
    /// known.
    ///
    /// Fetched live, each one's value goes with what it owed.
    async fn let_stale_writebacks_go(&self, source: &VaultSource) -> Result<(), Rejected> {
        // As it is kept now: set up anew since it was read, what it owes may
        // be written back after all.
        let Ok(source) = self.vault_source(&source.id).await else { return Ok(()) };
        if !writes_back_nowhere(source.provider, &source.settings, &source.node_settings) {
            return Ok(());
        }
        // Refused as the hub moves: let go at its next run, wherever that is.
        let writing = self.vault_writing().await?;
        // The store not read at all says nothing of what is owed: let go once
        // it is.
        let Ok(owed) = self.keys.writebacks_owed(&source.id) else { return Ok(()) };
        let told = told_by_writebacks(&self.keys, &source.id);
        let mut let_go = false;
        let mut values_went = false;
        let now = self.clock.now();
        for (name, mut prov) in self.keys.synced_items(&source.id) {
            if !matches!(prov.sync_state, SyncState::Pending | SyncState::Failed) {
                continue;
            }
            // Not read, its item says which it was: one deleted here is marked
            // so until a pull finds it upstream, which notes its version there.
            let deletes = match owed.items.iter().find(|queued| queued.name == name) {
                Some(queued) => queued.op == "delete",
                None => prov.tombstoned_at.is_some(),
            };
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
            let settled = if owes_upstream(&prov) { self.keys.set_provenance(&name, &prov).map(|_| false) } else { settled_as(&self.keys, &source, &name, &prov, now) };
            if let Ok(went) = settled {
                let _ = self.keys.writeback_done(&source.id, &name);
                values_went |= went;
                let_go = true;
            }
        }
        if values_went {
            scrubbed(&self.keys, &source);
        }
        // What is left behind, read or not: no push comes to let it go, and
        // the schedule would run the source for it every minute.
        for name in owed.items.iter().map(|queued| &queued.name).chain(&owed.unread) {
            let gone = match self.keys.try_provenance(name) {
                Ok(Some(prov)) if prov.source_id == source.id => match prov.sync_state {
                    // Nothing is owed of it any more. By its state alone, as
                    // `ready_writeback` has it.
                    SyncState::Synced | SyncState::Tombstoned => self.keys.writeback_done(&source.id, name),
                    _ => continue,
                },
                Ok(_) => self.keys.writeback_astray(&source.id, Some(name)),
                Err(_) => continue,
            };
            let_go |= gone.is_ok();
        }
        if !owed.unread.is_empty() {
            let _ = self.keys.writeback_astray(&source.id, None);
            let_go = true;
        }
        drop(writing);
        if let_go {
            failed_runs().remove(&source.id);
            let unwritten = failed_writeback_code(&self.keys, &source.id);
            let unread = keeps_unread(&self.keys, &source);
            let of = unread_of(unread, items_unread(&self.keys, &source));
            self.note_status(&source, |status| {
                // A pull that failed says so still.
                if is_push_error(status, &told, unread) {
                    // What is left failed, or still cannot be read, is told in
                    // its place: an item not read is a pull's to end.
                    told_or_cleared(status, told_beside(unwritten, of), now);
                }
            })
            .await;
        }
        Ok(())
    }

    /// What `source`, which is fetched live, never sends let go, then each value
    /// kept of it ([`values_let_go`]), and what that settles told on it. In that
    /// order: an edit let go is no change made here any more, and its value
    /// goes too. Under the source's run, which the caller holds. Refused only
    /// as the hub moves.
    async fn live_values_let_go(&self, source: &VaultSource, key: Option<&VaultSecretKey>) -> Result<(), Rejected> {
        self.let_stale_writebacks_go(source).await?;
        let told = told_by_writebacks(&self.keys, &source.id);
        let writing = self.vault_writing().await?;
        let now = self.clock.now();
        let conflicts = values_let_go(&self.keys, source, key, now);
        drop(writing);
        if conflicts {
            failed_runs().remove(&source.id);
            let unwritten = failed_writeback_code(&self.keys, &source.id);
            let unread = keeps_unread(&self.keys, source);
            let of = unread_of(unread, items_unread(&self.keys, source));
            self.note_status(source, |status| {
                // Its manager is asked for none of them any more. A pull that
                // failed says so still, and an item not read is a pull's to end.
                if is_push_error(status, &told, unread) {
                    told_or_cleared(status, told_beside(unwritten, of), now);
                }
            })
            .await;
        }
        Ok(())
    }

    /// Tells that the value of `name`, which `source` fetches live, was not let
    /// go, and has the next tick look through the source again
    /// ([`Self::live_values_swept`]).
    fn live_value_left(&self, source: &VaultSource, name: &str, why: &str) {
        eprintln!("pill-hub: the value kept of `{name}`, which source `{}` fetches live, was not let go: {why}", source.id);
        looked_through_again(&self.keys, &source.id);
    }

    /// A write-back owed, made ready to send: none for one left as it is (in
    /// conflict, locked by the Vault password, failed past its tries and not
    /// `asked` for) or with nothing to send any more, which alone is let go.
    /// What it is of that could not be read is no such one: refused, and
    /// still owed.
    fn ready_writeback(&self, source: &VaultSource, pushing: &Pushing<'_>, queued: &QueuedWriteback) -> Result<Option<(Owed, Push)>, String> {
        let Pushing { opened, asked, key, .. } = pushing;
        let Some(prov) = self.keys.try_provenance(&queued.name)? else {
            let _ = self.keys.writeback_done(&source.id, &queued.name);
            return Ok(None);
        };
        // Another source's by now: this one is owed nothing of it.
        if prov.source_id != source.id {
            let _ = self.keys.writeback_astray(&source.id, Some(&queued.name));
            return Ok(None);
        }
        if prov.sync_state == SyncState::Conflict {
            return Ok(None);
        }
        // As upstream has it, or gone there: what is owed is of one kept under
        // the name before it. By its state alone, never `tombstoned()`: a delete
        // the owner made is so too, pending or failed, and is owed still, as is
        // one found again upstream until the owner's own sync.
        if matches!(prov.sync_state, SyncState::Synced | SyncState::Tombstoned) {
            let _ = self.keys.writeback_done(&source.id, &queued.name);
            return Ok(None);
        }
        // Failed past its tries: kept owed, tried again on the owner's
        // own sync alone.
        if queued.attempts >= WRITEBACK_TRIES_MOST && !*asked {
            return Ok(None);
        }
        let op = if queued.op == "delete" { WritebackOp::Delete } else { WritebackOp::Upsert };
        let typed = self.keys.try_secret_typed(&queued.name)?.unwrap_or_default();
        let item = match op {
            WritebackOp::Delete => ExternalItem::new(prov.external_id.clone(), typed.label.clone().unwrap_or_default()).with(|i| i.kind = typed.kind),
            WritebackOp::Upsert => {
                let local = match self.keys.secret_for_upkeep(&queued.name, *key) {
                    Ok(local) => local,
                    // Locked by the Vault password: still owed, no try
                    // counted, sent when the owner syncs it from Settings
                    // unlocked.
                    Err(why) if is_vault_locked_err(&why) => return Ok(None),
                    Err(why) => return Err(why),
                };
                match local.as_deref().and_then(|text| item_of(text, &prov.external_id, &typed)) {
                    Some(item) => item,
                    None => {
                        let _ = self.keys.writeback_done(&source.id, &queued.name);
                        return Ok(None);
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
        let (item, changed) = match op {
            WritebackOp::Delete => (item, v::ItemField::ALL.into()),
            WritebackOp::Upsert => as_sent(&opened.salt, item, &prov)?,
        };
        // Told only where it says which urls are Pill's to take out.
        let given = if op == WritebackOp::Upsert && !create && changed.contains(&v::ItemField::Urls) { urls_given(prov.field_hashes.as_deref()) } else { None };
        let push = Push {
            op,
            changed,
            given,
            item: if create { item.with(|i| i.external_id.clear()) } else { item },
            base: if create { None } else { prov.external_hash.clone() },
        };
        Ok(Some((Owed { queued: queued.clone(), prov, op, local_hash, local_fields }, push)))
    }

    /// Counts a try of a write-back that could not be read to be sent.
    /// Whether that was its last: it is then failed, still owed, and tried
    /// again on the owner's own sync alone.
    fn writeback_unsent(&self, source: &VaultSource, queued: &QueuedWriteback, code: &str) -> bool {
        // Tried again on the owner's own sync: its tries begin again.
        if queued.attempts >= WRITEBACK_TRIES_MOST {
            let _ = self.keys.writeback_retry(&source.id, &queued.name);
        }
        if !self.keys.writeback_failed(&source.id, &queued.name, code).is_ok_and(|tries| tries >= WRITEBACK_TRIES_MOST) {
            return false;
        }
        if let Ok(Some(mut kept)) = self.keys.try_provenance(&queued.name) {
            kept.sync_state = SyncState::Failed;
            let _ = self.keys.set_provenance(&queued.name, &kept);
        }
        true
    }

    /// Sends a source the write-backs it is owed, [`batch_most`] at a time:
    /// those never tried first, then the least tried, each oldest first, so
    /// one its manager refuses every time holds back no other. One that meets
    /// an error the next would too ([`vs::SyncError::stops_batch`]) is the
    /// last this run: the rest stay owed, no try of theirs spent.
    ///
    /// What goes wrong is told on the source and backed off from
    /// ([`push_due`]), but never halts it: its pulls go on, and halt it
    /// themselves where its credential is refused. Nor does a write-back lift
    /// a halt, or end or stand in for a pull's error, whatever it met itself:
    /// only a pull does, or the source would read well with none made.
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
        // One made ready to send could not be read, whatever else is refused.
        let mut unread = pushing.unread;
        let mut read_only = false;
        let mut sent = false;
        loop {
            let writing = match self.vault_writing().await {
                Ok(writing) => writing,
                Err(refused) => {
                    report.moving = Some(refused);
                    return;
                }
            };
            // A batch's values are opened together, and no more of them.
            let mut owed = Vec::new();
            let mut pushes = Vec::new();
            while pushes.len() < batch_most(source.locality) {
                let Some(queued) = queue.next() else { break };
                match self.ready_writeback(source, pushing, &queued) {
                    Ok(Some((one, push))) => {
                        owed.push(one);
                        pushes.push(push);
                    }
                    Ok(None) => {}
                    // Given up on already: read or not, it waits for the
                    // owner's own sync.
                    Err(_) if queued.attempts >= WRITEBACK_TRIES_MOST && !pushing.asked => {}
                    // Not read here, never "nothing to send": kept owed, its
                    // try counted and backed off from as a refusal's is. Its
                    // code stands for no refusal's: `unread` tells of it.
                    Err(why) => {
                        eprintln!("pill-hub: the write-back of `{}` owed to source `{}` could not be read, and is still owed: {why}", queued.name, source.id);
                        unread = true;
                        refused_code.get_or_insert_with(|| STORE_FAILED.into());
                        if self.writeback_unsent(source, &queued, STORE_FAILED) {
                            report.failed += 1;
                            failed_code.get_or_insert_with(|| STORE_FAILED.into());
                        }
                    }
                }
            }
            drop(writing);
            if pushes.is_empty() {
                break;
            }
            sent = true;
            let (answers, not_opened) = self.push_some(source, pushing.opened, &pushing.ran, pushes).await;
            // Copied for a move meanwhile: what was sent is still owed in the
            // copy, and settles there. A change or a delete is found done by
            // its next pull, or told as a conflict by its manager, never
            // written over. A login made anew has no id there yet, nor a
            // version, to be known by: sent again it is made twice, and pulled
            // first it is another login beside this one, in conflict.
            //
            // Its names held until the policies of what goes are gone too.
            let names = names_held(&self.keys, [source.provider].into()).await;
            let writing = match self.vault_writing().await {
                Ok(writing) => writing,
                Err(refused) => {
                    report.moving = Some(refused);
                    return;
                }
            };
            // Items let go, whose policies go once the vault is written.
            let mut dropped = Vec::new();
            // Whether the value of one fetched live went, now that it is sent.
            let mut values_went = false;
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
                                dropped.push(queued.name.clone());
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
                        if !done {
                            let _ = self.keys.set_provenance(&queued.name, &kept);
                            continue;
                        }
                        // Sent, it is its manager's alone again.
                        match settled_as(&self.keys, source, &queued.name, &kept, now) {
                            Ok(went) => values_went |= went,
                            Err(why) => {
                                let _ = self.keys.set_provenance(&queued.name, &kept);
                                if source.mode == SyncMode::JitMetadata {
                                    self.live_value_left(source, &queued.name, &why);
                                }
                            }
                        }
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
                        pushed_any = true;
                        report.pushed += 1;
                        let _ = self.keys.writeback_done(&source.id, &queued.name);
                        if self.keys.drop_secret(&queued.name).unwrap_or(false) {
                            dropped.push(queued.name.clone());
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
            // Once for the batch: it writes the whole file anew.
            if values_went {
                scrubbed(&self.keys, source);
            }
            drop(writing);
            self.clear_policies_as_owner(&dropped).await;
            drop(names);
            if short || stopped.is_some() || report.error.as_deref() == Some("machine_away") {
                break;
            }
        }
        if read_only {
            let _writing = match self.vault_writing().await {
                Ok(writing) => writing,
                Err(refused) => {
                    report.moving = Some(refused);
                    return;
                }
            };
            // Told on each item too, so nothing waiting on this run is kept
            // for a vault that takes no change.
            for (name, mut prov) in self.keys.synced_items(&source.id) {
                prov.read_only = true;
                let _ = self.keys.set_provenance(&name, &prov);
            }
        }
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
        let unread = unread || keeps_unread(&self.keys, source);
        let of = unread_of(unread, pushing.left_unread || items_unread(&self.keys, source));
        // Whether a pull left something unread, told beside another's error
        // since. One only a write-back met is over once that goes through: no
        // pull missed it.
        let passed_over = pushing.left_unread || source.status.unread && source.status.last_error_code.as_deref() != Some(STORE_FAILED);
        let mut untold = false;
        // As the run ends: a long one's backoff is not over before it is.
        let ended = self.clock.now();
        self.note_status(source, |status| {
            let (owner, ends) = (error_of(status, &told, unread), is_push_error(status, &told, unread));
            // Noted of one from before: by the next run, `told` may have a
            // pull's code too.
            status.last_error_source = owner;
            // Told beside a write-back's error, which takes the one code.
            status.unread |= unread;
            if pushed_any {
                status.last_push_at = Some(now);
            }
            if read_only {
                // Until a pull finds it written back again.
                status.supports_writeback = false;
            }
            if let Some(code) = error.clone() {
                // What its pull met is no nearer for a write-back, and told
                // over would go with that one: the next pull tells.
                if owner == Some(VaultErrorSource::Pull) {
                    untold = true;
                } else {
                    // One not read hides none given up on before.
                    let code = if unread && code == STORE_FAILED { unwritten.unwrap_or(code) } else { code };
                    // Nor is an item a pull passed over a write-back's to end.
                    let whose = if code == STORE_FAILED && passed_over { of.unwrap_or(VaultErrorSource::Push) } else { VaultErrorSource::Push };
                    told_or_cleared(status, Some((code, whose)), ended);
                }
                // Its backoff runs from this one ([`push_due`]), told or not.
                status.last_error_at = Some(ended);
            } else if pushed_any && ends || unread && status.last_error_code.is_none() {
                // Over once one goes through with none left failed (VS-1R M4),
                // nor any that cannot be read: that is told in its place.
                told_or_cleared(status, told_beside(unwritten, of), ended);
            }
        })
        .await;
        // The source tells a pull's error in its place: whoever asked is told.
        if untold && report.error.is_none() {
            report.error = error;
        }
        if unread && report.error.is_none() {
            report.error = Some(STORE_FAILED.into());
        }
    }

    // ----------------------------------------------------------- status

    /// Writes a source's status: `change` applied to the one kept, and its
    /// counts, and whether anything of it cannot be read, read again from
    /// `keys.db`.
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
        self.note_judged(id, None, change).await;
    }

    /// [`Self::note_kept`], of a run that read the source when its
    /// [`VaultSource::reach`] was `judged`: what it notes, an error that halts
    /// nothing too, holds for the source as that run knew it. None: a halt
    /// alone is judged, on the source as it is kept.
    async fn note_judged(&self, id: &str, judged: Option<u64>, change: impl FnOnce(&VaultSource, &mut VaultSourceStatus) -> bool) {
        let Ok(kept) = self.vault_source(id).await else { return };
        let mut status = kept.status.clone();
        status.unread = keeps_unread(&self.keys, &kept);
        if !change(&kept, &mut status) {
            return;
        }
        // Of that error alone: over once another is told, or none. An edit
        // that lifts its halt opens no vault: the next pull tells.
        if status.last_error_code.as_deref() != Some(SHARE_NOT_FOUND) {
            status.lost_vaults.clear();
        }
        // Whose error it is goes with the error.
        if status.last_error_code.is_none() {
            status.last_error_source = None;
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
        // And any halt, or whatever a run judged, for how the source reached
        // its manager then: what the owner changed of that since (a new
        // credential, other settings) may have mended it, and is never halted,
        // or put off, for what was.
        let if_reach = judged.or_else(|| status.halted.then_some(kept.reach));
        // Each write its own id: two in one millisecond are never taken for
        // one replayed.
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let write = format!("vault-status:{id}:{}:{n}:{}", self.clock.now(), crate::keys::random_hex(4).unwrap_or_default());
        if let Err(err) = self.record.hub(write, Command::HubVaultSourceStatus(v::VaultSourceStatusSet { id: id.to_owned(), status, if_locality, if_reach })).await {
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
        self.note_judged(&source.id, Some(source.reach), |kept, status| {
            failed(status, kept, code, halts, now);
            true
        })
        .await;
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
    ///
    /// Which vaults it lost is told where this refusal says: those an earlier
    /// pull told of are not known to be lost still.
    async fn note_pull_refused(&self, source: &VaultSource, refused: &NotRun) {
        let now = self.clock.now();
        let code = refused.status_code();
        let halts = refused.permanent() || v::error_halts(refused.0);
        self.note_judged(&source.id, Some(source.reach), |kept, status| {
            failed(status, kept, &code, halts, now);
            status.lost_vaults = match &refused.1 {
                Some(vs::SyncError::VaultsLost { named, open }) => lost_from_scope(&self.keys, kept, named, open),
                _ => Vec::new(),
            };
            true
        })
        .await;
    }

    /// A due pull no machine of the pool could run: owed the moment one
    /// comes back, each slot missed meanwhile counted.
    async fn note_behind(&self, source: &VaultSource, now: Millis) {
        self.note_judged(&source.id, Some(source.reach), |kept, status| {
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
            status.last_error_source = Some(VaultErrorSource::Pull);
            status.last_error_at = Some(now);
            status.next_pull_at = kept.schedule.next_after(Some(now), now);
            true
        })
        .await;
    }

    /// [`WayIn::clear_policies_of`] items let go in the background, or by a
    /// member who may be no owner, as the workspace's owner.
    pub(crate) async fn clear_policies_as_owner(&self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let why = match self.an_owner().await {
            Ok(Some(owner)) => return self.clear_policies_of(&owner, &format!("vault-prune:{}:{}", self.clock.now(), crate::keys::random_hex(4).unwrap_or_default()), names).await,
            Ok(None) => "the workspace has no owner".to_owned(),
            Err(why) => format!("the workspace's owner could not be read: {why}"),
        };
        for name in names {
            eprintln!("pill-hub: `{name}` was let go, but any vault policy of it was not: {why}");
        }
    }

    /// The workspace's owner, as whom the hub lets a policy go.
    async fn an_owner(&self) -> Result<Option<Actor>, String> {
        let owner = self.record.read_fast(|store| Ok(store.all::<Member>()?.into_iter().filter(|m| m.role == MemberRole::Owner && !m.revoked).map(|m| m.id).min_by(|a, b| a.as_str().cmp(b.as_str())))).await;
        Ok(owner.map_err(|err| err.to_string())?.map(|member| Actor::Member { member }))
    }

    /// The scheduler's tick: each source due (its pull's time come, owed
    /// since its machines were away and one is back, or write-backs owed)
    /// runs once; one due whose machines are all away waits, counted. A
    /// halted source waits for the owner; a failing one for its backoff. Then
    /// what is past its grace goes, of those too, and each value still kept of
    /// one fetched live; and last, every copy of what was let go, here or
    /// anywhere else.
    pub async fn vault_sync_tick(&self) {
        self.due_sources_run().await;
        self.live_values_swept().await;
        self.tombstones_let_go().await;
        self.let_go_swept(false).await;
    }

    /// Has no copy of `keys.db` the hub keeps hold what was let go of it
    /// ([`crate::keys::Keys::gone_swept`]): at once where `asked`. What could
    /// not be done is said, and done by a later tick.
    pub(crate) async fn let_go_swept(&self, asked: bool) {
        // Written down, for the hub that is left standing to do.
        if self.keys.not_moving().is_err() {
            return;
        }
        let (keys, now) = (self.keys.clone(), self.clock.now());
        let swept = tokio::task::spawn_blocking(move || keys.gone_swept(asked, now)).await.unwrap_or_else(|err| Err(err.to_string()));
        if let Err(why) = swept {
            eprintln!("pill-hub: a secret let go may stay in keys.db's free pages or in a copy an update made of it a while; it is tried again: {why}");
        }
    }

    /// Lets go of every value still kept of a source fetched live, whether or
    /// not it is ever run again (as [`Self::tombstones_let_go`] has it): those
    /// a hub from before this kept past the change, and those a move, a stop or
    /// an error kept from going. Once for each source, as is then noted
    /// ([`Keys::holds_no_value`]), but for what is owed for good since, and what
    /// is left in the file ([`Keys::left_in_file`]), scrubbed until it is not. A
    /// source running now is left to the next tick.
    async fn live_values_swept(&self) {
        let Ok(sources) = self.vault_sources().await else { return };
        let holds = |source: &VaultSource| source.mode == SyncMode::JitMetadata && (!self.keys.holds_no_value(&source.id) || self.keys.left_in_file(&source.id) || self.keys.synced_items(&source.id).iter().any(|(_, prov)| owes_for_good(source, prov)));
        for source in sources.iter().filter(|source| holds(source)) {
            let Some(_held) = Running::take(&source.id) else { continue };
            // As it is under its run.
            let Ok(source) = self.vault_source(&source.id).await else { continue };
            // A hub being moved, or that has, lets go of nothing.
            if holds(&source) && self.live_values_let_go(&source, None).await.is_err() {
                return;
            }
        }
    }

    /// Lets go of every source's items past their grace, with their policies,
    /// whether or not it is ever pulled again: one halted, paused, synced only
    /// when asked, or whose machines are away is not, and the owner was told
    /// they are deleted by then. After the runs due, so one a pull finds again
    /// is kept. A source running now is left to the next tick.
    async fn tombstones_let_go(&self) {
        let now = self.clock.now();
        let due: BTreeSet<String> = match self.keys.try_provenances() {
            Ok(kept) => kept.items.into_values().filter(|prov| past_grace(prov, now) && !owes_upstream(prov)).map(|prov| prov.source_id).collect(),
            Err(why) => return eprintln!("pill-hub: which synced items are past their grace was not read: {why}"),
        };
        for id in due {
            let Some(_held) = Running::take(&id) else { continue };
            // As it is under its run: one disconnected since is no more the
            // record's, and what becomes of its items the owner said then.
            let Ok(source) = self.vault_source(&id).await else { continue };
            // Until the policies of what goes are gone too.
            let _names = names_held(&self.keys, [source.provider].into()).await;
            let mut pruned = Vec::new();
            let done = {
                // A hub being moved, or that has, lets go of nothing.
                let Ok(_writing) = self.vault_writing().await else { return };
                past_grace_let_go(&self.keys, &source, now, &mut pruned)
            };
            if let Err(why) = done {
                eprintln!("pill-hub: source `{id}`'s items past their grace were not all let go: {why}");
            }
            self.clear_policies_as_owner(&pruned).await;
        }
    }

    /// Runs each source due, once ([`Self::vault_sync_tick`]).
    async fn due_sources_run(&self) {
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
            // One not read is tried, which counts it and tells of it.
            let settled = |queued: &&QueuedWriteback| !matches!(self.keys.try_provenance(&queued.name), Ok(Some(prov)) if prov.sync_state == SyncState::Conflict);
            let written = self.keys.writebacks_owed(&source.id);
            // One owed that cannot be read makes no push due: told here, or it
            // would wait unsaid for the next pull: beside another's error too.
            if (source.status.last_error_code.is_none() || !source.status.unread) && !written.as_ref().is_ok_and(|owed| owed.unread.is_empty()) {
                self.note_status(&source, |status| {
                    if status.last_error_code.is_none() {
                        told_or_cleared(status, Some((STORE_FAILED.into(), VaultErrorSource::Push)), now);
                    }
                })
                .await;
            }
            let owed: Vec<(u32, Millis)> = written.unwrap_or_default().items.iter().filter(|queued| queued.attempts < WRITEBACK_TRIES_MOST).filter(readable).filter(settled).map(|queued| (queued.attempts, queued.queued_at)).collect();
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
                                self.note_judged(&source.id, Some(source.reach), |kept, status| {
                                    status.missed_pulls = status.missed_pulls.saturating_add(1);
                                    status.next_pull_at = kept.schedule.next_after(Some(now), now);
                                    true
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
    // As last synced, where that was noted; else as kept until now.
    let synced = prov.field_hashes.clone().unwrap_or_else(|| field_hashes(salt, before));
    manager_takes_fields(source, name, prov, salt, before, wanted, &changed_fields(salt, wanted, Some(&synced)))
}

/// [`manager_takes_edit`], asked of the fields `changed` alone.
fn manager_takes_fields(source: &VaultSource, name: &str, prov: &Provenance, salt: &[u8], before: &ExternalItem, wanted: &ExternalItem, changed: &BTreeSet<v::ItemField>) -> Result<(), Rejected> {
    let registry = hub_registry();
    let Some(adapter) = registry.get(source.provider) else { return Ok(()) };
    let settings = v::effective_settings(&source.settings, &source.node_settings, None);
    let taken = if prov.external_hash.is_none() {
        adapter.check_writeback_create(&settings, wanted)
    } else {
        let mut there = before.clone();
        let mut known = true;
        if changed.contains(&v::ItemField::Urls) {
            let synced = prov.field_hashes.clone().unwrap_or_else(|| field_hashes(salt, before));
            let urls = urls_upstream(prov, salt, &synced, before, wanted);
            known = urls.is_some();
            there.urls = urls.unwrap_or_default();
        }
        adapter.check_writeback_edit(&settings, &there, wanted, changed).and_then(|()| {
            if known {
                return Ok(());
            }
            // Asked as if one of upstream's were let go: a manager that takes
            // that takes any, one that does not is never sent a guess.
            there.urls = vec![SOME_URL_THERE.to_owned()];
            adapter.check_writeback_edit(&settings, &there, wanted, changed)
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
    /// Every vault the credential opens ([`vs::PullBatch::vaults_open`]).
    pub vaults_open: Option<&'a BTreeSet<String>>,
    /// The vaults the owner says are gone for good, by id
    /// ([`v::LostVault::id`]).
    pub vaults_gone: Option<&'a BTreeSet<String>>,
}

/// How a run sends its write-backs.
struct Pushing<'a> {
    opened: &'a Opened,
    /// Where its pull ran, first asked.
    ran: Option<Ran>,
    asked: bool,
    /// Whether its pull told of an item it could not read.
    unread: bool,
    /// Whether that is more than a write-back owed ([`Reconciled::left_unread`]).
    left_unread: bool,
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
    /// Every vault the credential opens ([`vs::PullBatch::vaults_open`]).
    vaults_open: Option<BTreeSet<String>>,
    /// The ids of those read and not kept ([`vs::PullBatch::not_kept`]); none
    /// where an older machine's pull left them out untold.
    not_kept: Option<Vec<String>>,
    ran: Ran,
}

/// One write-back, as sent.
struct Push {
    op: WritebackOp,
    item: ExternalItem,
    base: Option<String>,
    changed: std::collections::BTreeSet<v::ItemField>,
    /// The urls it had here at its last sync ([`URLS_GIVEN`]).
    given: Option<BTreeSet<String>>,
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
/// where one is: what its status says while any is failed. A refusal before
/// one that could only not be read, which `unread` tells.
fn failed_writeback_code(keys: &Keys, source_id: &str) -> Option<String> {
    let mut codes: Vec<String> = keys.writebacks(source_id).into_iter().rev().filter(|queued| given_up(keys, queued)).filter_map(|queued| queued.last_error).collect();
    let first = codes.iter().position(|code| code != STORE_FAILED).unwrap_or(0);
    (!codes.is_empty()).then(|| codes.swap_remove(first))
}

/// The one code a source tells once nothing else is wrong with it, and whose
/// it is: why a write-back was given up on (`unwritten`), or else that
/// something of it cannot be read, which its status says beside the first
/// (`unread`: [`unread_of`]). One given up on unread hides no pull's.
fn told_beside(unwritten: Option<String>, unread: Option<VaultErrorSource>) -> Option<(String, VaultErrorSource)> {
    match unwritten {
        Some(code) if code != STORE_FAILED || unread != Some(VaultErrorSource::Pull) => Some((code, VaultErrorSource::Push)),
        _ => unread.map(|of| (STORE_FAILED.to_owned(), of)),
    }
}

/// Whose error it is that something cannot be read, where something is
/// (`unread`): a pull's where an item is (`items`), which only a pull that
/// reads it ends, or else of what is owed alone.
fn unread_of(unread: bool, items: bool) -> Option<VaultErrorSource> {
    unread.then_some(if items { VaultErrorSource::Pull } else { VaultErrorSource::Push })
}

/// Whether `status` tells an error a write-back may have met: not one that is
/// a pull's alone, or of where the source syncs.
fn may_be_writebacks(status: &VaultSourceStatus) -> bool {
    status.last_error_code.as_deref().is_some_and(|code| !matches!(code, "machine_away" | "mass_tombstone_guard" | LOCALITY_MISMATCH))
}

/// Whose error `status` tells, where it tells one. What halted the source, or
/// is of vaults it lost ([`tells_lost`]), is a pull's whatever is noted.
///
/// One of a hub from before notes none. It is then a write-back's only where
/// one was refused with it (`told`: [`told_by_writebacks`]) and it is of
/// nothing still `unread` ([`tells_unread`]); any other is taken for a pull's,
/// which the next pull ends.
fn error_of(status: &VaultSourceStatus, told: &BTreeSet<String>, unread: bool) -> Option<VaultErrorSource> {
    let code = status.last_error_code.as_deref()?;
    if status.halted || tells_lost(status) {
        return Some(VaultErrorSource::Pull);
    }
    let writebacks = || !tells_unread(status, unread) && may_be_writebacks(status) && told.contains(code);
    Some(status.last_error_source.unwrap_or_else(|| if writebacks() { VaultErrorSource::Push } else { VaultErrorSource::Pull }))
}

/// Whether the error `status` tells is a write-back's ([`error_of`]) that goes
/// with it: not of something still `unread`, whatever a write-back met.
fn is_push_error(status: &VaultSourceStatus, told: &BTreeSet<String>, unread: bool) -> bool {
    error_of(status, told, unread) == Some(VaultErrorSource::Push) && !tells_unread(status, unread)
}

/// Whether `status` tells of an item that could not be read, and still cannot
/// (`unread`): only a pull that reads it says otherwise.
fn tells_unread(status: &VaultSourceStatus, unread: bool) -> bool {
    unread && status.last_error_code.as_deref() == Some(STORE_FAILED)
}

/// Why what is kept of an item was not opened for a change of it: locked, not
/// read just then (the same may be asked again), or read and does not open,
/// which asking again does not mend.
fn upkeep_refused(why: String) -> Rejected {
    if is_vault_locked_err(&why) {
        Rejected::not_allowed(crate::vault_unlock::SETTINGS_LOCKED)
    } else if is_unread_err(&why) {
        Rejected::Failed { error: why }
    } else {
        Rejected::invalid(why)
    }
}

/// Whether an item the source synced cannot be read now.
fn items_unread(keys: &Keys, source: &VaultSource) -> bool {
    kept_of(keys, source).map_or(true, |kept| !kept.unread.is_empty())
}

/// Whether an item the source synced (where it came from, or what is noted of
/// it), or what it is owed, cannot be read now: of one changed here, what
/// would be sent of it too ([`sends_unread`]).
fn keeps_unread(keys: &Keys, source: &VaultSource) -> bool {
    items_unread(keys, source)
        || keys.synced_notes_unread(&source.id).unwrap_or(true)
        || keys.writebacks_owed(&source.id).map_or(true, |owed| !owed.unread.is_empty() || owed.items.iter().any(|queued| sends_unread(keys, source, queued)))
}

/// Whether what a write-back owed would send (its login's kind, label and
/// value) cannot be read, as [`WayIn::ready_writeback`] has it. One the Vault
/// password locks is not unread: with no key to try it by, its last try tells.
fn sends_unread(keys: &Keys, source: &VaultSource, queued: &QueuedWriteback) -> bool {
    // Its provenance not read is told by `kept_of`; and nothing is sent of
    // another source's by now, nor of one as upstream has it.
    let Ok(Some(prov)) = keys.try_provenance(&queued.name) else { return false };
    if prov.source_id != source.id || matches!(prov.sync_state, SyncState::Synced | SyncState::Tombstoned) {
        return false;
    }
    let Ok(typed) = keys.try_secret_typed(&queued.name) else { return true };
    if queued.op == "delete" {
        return false;
    }
    match keys.secret_for_upkeep(&queued.name, None) {
        Ok(value) => typed.is_some_and(|typed| typed.kind == SecretKind::Totp) && value.is_some_and(|value| !crate::vault::is_jit(&value) && crate::vault::totp_uri_of(&value).is_err()),
        Err(why) if is_vault_locked_err(&why) => queued.last_error.as_deref() == Some(STORE_FAILED),
        Err(_) => true,
    }
}

/// What the source's write-backs were last refused with: each still owed, and
/// its last run that failed, which knows it of one edited again since.
fn told_by_writebacks(keys: &Keys, source_id: &str) -> BTreeSet<String> {
    let of_run = failed_runs().get(source_id).map(|failed| failed.code.clone());
    keys.writebacks(source_id).into_iter().filter_map(|queued| queued.last_error).chain(of_run).collect()
}

/// `status` telling `told` as its last error, a code and whose it is, at `now`
/// unless it told the same code already; none told where there is none.
fn told_or_cleared(status: &mut VaultSourceStatus, told: Option<(String, VaultErrorSource)>, now: Millis) {
    let (code, of) = told.unzip();
    let code = code.map(|code| if v::error_code_ok(&code) { code } else { "provider_error".to_owned() });
    // The same code may be another's by now: a pull's that went through, and
    // a write-back's still.
    status.last_error_source = of;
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
    // A write-back refused beside a pull's error leaves that one told, and is
    // backed off from all the same. Not beside its machines being away, whose
    // return waits for nothing.
    let refused_beside = || status.last_error_code.as_deref() != Some("machine_away") && (runs > 0 || status.last_error_source.is_some());
    let Some(at) = status.last_error_at.filter(|_| tries > 0 && (may_be_writebacks(status) || refused_beside())) else { return true };
    let untried = || owed.iter().filter(|(tries, _)| *tries == 0).map(|(_, queued_at)| *queued_at);
    if untried().next().is_some() && untried().all(|queued_at| queued_at > at) {
        return true;
    }
    at + v::retry_backoff_ms(tries) <= now
}


mod retake;
#[cfg(test)]
mod tests;
