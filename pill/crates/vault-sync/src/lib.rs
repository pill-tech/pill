//! Password manager sync (VS-1): what every manager's adapter implements
//! ([`VaultSyncAdapter`]), the registry the hub and the node dispatch
//! through ([`ProviderRegistry`]), and the pure pieces both sides share:
//! an item's keyed fingerprint ([`item_hash`]), URLs and domains
//! normalized ([`domain`]), and the namespaced vault names synced items are
//! kept under ([`vault_key`]), never colliding with a name kept by hand.
//!
//! Each of the seven managers has a file of its own under
//! [`providers`]: its adapter, written and tested apart from the others.
//!
//! Nothing here keeps a value: an [`ExternalItem`] wipes its secret fields
//! when it goes, and `Debug` prints none of them.
//!
//! # The contract every adapter keeps
//!
//! - **Credentials**: a source's credential reaches the adapter as one
//!   string ([`SourceSecrets::credential`]). A provider that needs several
//!   values (a client id and secret, a master password and a key file's
//!   passphrase) takes them as one JSON object
//!   (`{"client_id": "...", "client_secret": "..."}`). A credential is
//!   handed to a CLI on its standard input or in its environment, never on
//!   its argument list, and never logged.
//! - **Settings**: everything else a provider needs that is no secret (a
//!   vault server's address, a region, an account, a database file's path)
//!   comes as `settings` (`pill_proto::vault::check_settings`), the
//!   machine's own over the source's.
//! - **Pull**: every item in scope, normalized. An adapter that can read
//!   only what changed since `since` says `complete: false`, so nothing
//!   missing is taken as deleted.
//! - **Push is a patch**: it writes only the fields named in
//!   [`PushRequest::changed`], read from the request's item, leaving every
//!   other field upstream, and everything upstream keeps that Pill does not
//!   (custom fields, passkeys, attachments, tags, urls Pill could not read
//!   or a pull did not carry), as it is. It applies only while upstream's revision is still
//!   `base_revision`; else it answers [`PushOutcome::Conflict`] with
//!   upstream's item, never writing over it. An item with an empty
//!   `external_id` is created whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;
use zeroize::Zeroizing;

pub mod cli;
pub mod domain;
pub mod hash;
pub mod keys;
pub mod memory;
pub mod providers;

pub use domain::{extract_etld_plus_one, host_of, normalize_url, origin_allowed, origin_of};
pub use hash::{item_hash, item_hash_hex_salt, url_fingerprints};
pub use keys::{slug, vault_key};
pub use pill_proto::vault::{
    ExternalItem, ProbeState, ProviderProbe, SyncLocality, SyncMode, VaultProvider, VaultSourceScope,
};
pub use pill_proto::wire::WritebackOp;

/// What a manager can do, as its adapter says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderCapabilities {
    /// Writes an item back (two-way sync).
    pub supports_writeback: bool,
    /// Fetches one item's values when used (`jit_metadata`).
    pub supports_jit: bool,
    /// Runs on the hub with a sealed credential, 24/7.
    pub supports_hub_cloud: bool,
    /// Runs on an owner's machine (a desktop app, a local file).
    pub supports_machine_local: bool,
    /// Where a new source of it syncs unless the owner says.
    pub default_locality: SyncLocality,
}

impl ProviderCapabilities {
    /// Whether it runs where a source of `locality` syncs: on the hub, or
    /// on an owner's machine.
    pub fn runs_at(&self, locality: SyncLocality) -> bool {
        match locality {
            SyncLocality::Hub => self.supports_hub_cloud,
            SyncLocality::MachinePool => self.supports_machine_local,
        }
    }
}

/// Where a probe runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbeContext {
    /// On the hub itself (cloud credentials), not a machine.
    pub on_hub: bool,
    /// In a cloud sandbox: every machine-local manager is unavailable.
    pub in_sandbox: bool,
    /// `std::env::consts::OS` of where it runs.
    pub os: String,
    /// Non-secret settings to probe with (a source's, on this machine).
    pub settings: BTreeMap<String, String>,
}

impl ProbeContext {
    /// Here, as this process sees it.
    pub fn here(on_hub: bool, in_sandbox: bool) -> ProbeContext {
        ProbeContext { on_hub, in_sandbox, os: std::env::consts::OS.to_owned(), settings: BTreeMap::new() }
    }
}

/// What a probe found: [`ProviderProbe`].
pub type ProbeResult = ProviderProbe;

/// A source's credential and fingerprint key, for one call alone: wiped
/// when it goes, never printed.
#[derive(Clone, Default)]
pub struct SourceSecrets {
    /// The source's fingerprint key: an item's revision where the
    /// manager keeps none ([`item_hash`]).
    pub salt: Zeroizing<Vec<u8>>,
    /// The provider's credential (a token, a database's password).
    pub credential: Option<Zeroizing<String>>,
}

impl fmt::Debug for SourceSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceSecrets").field("salt", &"..").field("credential", &self.credential.as_ref().map(|_| "..")).finish()
    }
}

/// Read a source's items.
#[derive(Clone, Debug, Default)]
pub struct PullRequest {
    pub source_id: String,
    pub scope: VaultSourceScope,
    pub mode: SyncMode,
    /// Only items changed since, where the manager can tell (an adapter
    /// that cannot returns every item, `complete`).
    pub since: Option<pill_proto::Millis>,
    pub secrets: SourceSecrets,
    /// Non-secret settings, the machine's own over the source's.
    pub settings: BTreeMap<String, String>,
}

/// What a pull read: each item wiped when it goes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PullBatch {
    pub items: Vec<ExternalItem>,
    /// Every item in scope (so one missing was deleted upstream), not
    /// only those changed since.
    pub complete: bool,
    /// Items were left out to keep it within [`PULL_BYTES_MOST`] (never
    /// `complete` then).
    pub truncated: bool,
    /// Whether what was read is written back, where the pull tells (a
    /// database file of a kind only read); none: as the provider says under
    /// the source's settings ([`VaultSyncAdapter::writes_back`]).
    pub supports_writeback: Option<bool>,
    /// The manager's vaults this pull read whole, by every id an item of
    /// theirs may be kept under (`<id>:<item>`), where the manager tells: an
    /// item missing from a vault not among them is one the credential may
    /// open no more, never one deleted. None: not told. Never on the wire.
    pub vaults_listed: Option<BTreeSet<String>>,
    /// Every vault the credential opens, read whole or not and in scope or
    /// not, by the same ids, where the manager tells: one among them is never
    /// one lost. None: not told. Never on the wire.
    pub vaults_open: Option<BTreeSet<String>>,
    /// The ids of those read and not kept ([`bounded_for`]: no password or
    /// TOTP key, or one too long to be one): there all the same, never ones
    /// deleted.
    pub not_kept: Vec<String>,
}

/// A manager's vault the credential opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenVault {
    /// Every id an item of it may be kept under (`<id>:<item>`).
    pub ids: BTreeSet<String>,
    /// What it is called now.
    pub name: String,
}

/// Write one item back.
#[derive(Clone, Debug)]
pub struct PushRequest {
    pub source_id: String,
    pub op: WritebackOp,
    /// For an update or a delete, its `external_id` names the upstream
    /// item; empty for a new one.
    pub item: ExternalItem,
    /// The revision upstream had at the last sync: the write applies only
    /// while upstream still has it.
    pub base_revision: Option<String>,
    /// The fields changed here: the write patches these alone. Every field
    /// for a new item (empty `external_id`).
    pub changed: BTreeSet<pill_proto::vault::ItemField>,
    /// The urls Pill had of the item at its last sync, pulled or pushed, by
    /// their fingerprints ([`url_fingerprints`]): of upstream's, only one of
    /// these is Pill's to take out. None: not noted, or a push that does not
    /// change the item's urls (or makes a new one), which takes none out. One
    /// that does goes then by what a pull carries of upstream as it is now,
    /// which is right only while nothing was pushed since that pull.
    pub urls_given: Option<BTreeSet<String>>,
    pub secrets: SourceSecrets,
    /// Non-secret settings, the machine's own over the source's.
    pub settings: BTreeMap<String, String>,
}

impl PushRequest {
    pub(crate) fn urls_had(&self) -> UrlsHad<'_> {
        UrlsHad { salt: &self.secrets.salt, given: self.urls_given.as_ref() }
    }
}

/// Which urls of an item upstream Pill had at its last sync
/// ([`PushRequest::urls_given`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct UrlsHad<'a> {
    pub salt: &'a [u8],
    pub given: Option<&'a BTreeSet<String>>,
}

impl UrlsHad<'_> {
    /// For each of `there` (upstream's urls, trimmed, in the order a pull
    /// reads them), its normalized form where Pill had it; none for one Pill
    /// never could: one it cannot read, one longer than [`URL_BYTES_MOST`], one
    /// past the first [`URLS_MOST`] a pull carries.
    ///
    /// An entry with more than those has another move up among them as one is
    /// let go, which Pill has not until it pulls again: told by what was noted
    /// as given. One past them that was, and is not among them too, is one
    /// Pill put there itself.
    pub(crate) fn among(&self, there: &[&str]) -> Vec<Option<String>> {
        let mut carried = 0usize;
        let read: Vec<(bool, Option<String>)> = there
            .iter()
            .map(|url| {
                if !url_fits(url) {
                    return (false, None);
                }
                carried += 1;
                (carried <= URLS_MOST, normalize_url(url))
            })
            .collect();
        let first: BTreeSet<&String> = read.iter().filter(|(carried, _)| *carried).filter_map(|(_, form)| form.as_ref()).collect();
        read.iter()
            .map(|(carried, form)| {
                let form = form.as_ref()?;
                let had = match self.given {
                    None => *carried,
                    Some(given) => given.contains(&hash::url_fingerprint(self.salt, form)) && (*carried || !first.contains(form)),
                };
                had.then(|| form.clone())
            })
            .collect()
    }
}

/// Whether a pull carries a url of this length ([`bounded`]).
pub(crate) fn url_fits(url: &str) -> bool {
    !url.is_empty() && url.len() <= URL_BYTES_MOST
}

/// Where a url Pill holds (`held`, normalized) is past the first [`URLS_MOST`]
/// of `there` a pull carries: its place, and that of the last among them that
/// is none Pill holds (else one that says again what one before it does), to
/// change places with. The next pull would else leave out here what was just
/// written there. None once every one is among them. The one at `immovable`
/// keeps its place: what it says counts, but none takes it.
///
/// Each change of places brings one Pill holds nearer the front, and puts back
/// none it needs: asked again until none is left, it ends.
pub(crate) fn url_to_move_up(there: &[&str], held: &BTreeSet<String>, immovable: Option<usize>) -> Option<(usize, usize)> {
    let fits: Vec<usize> = (0..there.len()).filter(|at| url_fits(there[*at])).collect();
    let (carried, past) = fits.split_at_checked(URLS_MOST)?;
    let held_at = |at: usize| normalize_url(there[at]).filter(|form| held.contains(form));
    let mut first: BTreeSet<String> = BTreeSet::new();
    let (mut spare, mut again) = (None, None);
    for at in carried {
        match held_at(*at).map(|form| first.insert(form)) {
            _ if immovable == Some(*at) => {}
            None => spare = Some(*at),
            Some(false) => again = Some(*at),
            Some(true) => {}
        }
    }
    let past = past.iter().copied().find(|at| held_at(*at).is_some_and(|form| !first.contains(&form)))?;
    Some((past, spare.or(again)?))
}

/// How a write-back went: applied, or upstream changed since (its item
/// comes back, never written over).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome {
    Applied { external_id: String, new_hash: String, updated_at: Option<pill_proto::Millis> },
    Conflict { upstream: ExternalItem },
}

impl From<PushOutcome> for pill_proto::wire::PushResult {
    fn from(outcome: PushOutcome) -> pill_proto::wire::PushResult {
        match outcome {
            PushOutcome::Applied { external_id, new_hash, updated_at } => pill_proto::wire::PushResult::Applied { external_id, new_hash, updated_at },
            PushOutcome::Conflict { upstream } => pill_proto::wire::PushResult::Conflict { upstream },
        }
    }
}

impl From<pill_proto::wire::PushResult> for PushOutcome {
    fn from(result: pill_proto::wire::PushResult) -> PushOutcome {
        match result {
            pill_proto::wire::PushResult::Applied { external_id, new_hash, updated_at } => PushOutcome::Applied { external_id, new_hash, updated_at },
            pill_proto::wire::PushResult::Conflict { upstream } => PushOutcome::Conflict { upstream },
        }
    }
}

/// Fetch one item's values when used (`jit_metadata`).
#[derive(Clone, Debug)]
pub struct JitFetchRequest {
    pub source_id: String,
    pub external_id: String,
    /// The manager's vault the item is in, as its last pull said (none for
    /// one synced before it was kept): a manager that looks an item up by
    /// vault needs no search of every vault for it.
    pub vault: Option<String>,
    pub secrets: SourceSecrets,
    /// Non-secret settings, the source's.
    pub settings: BTreeMap<String, String>,
}

/// A [`SyncError::Provider`]'s fixed detail: the manager's server takes no
/// more logins for now.
pub const RATE_LIMITED: &str = "rate_limited";
/// A [`SyncError::Provider`]'s fixed detail: the manager's server did not
/// answer.
pub const SERVER_UNREACHABLE: &str = "server_unreachable";

/// A vault the credential cannot open (any more): of its items, nothing is
/// known.
pub const SHARE_NOT_FOUND: &str = "share_not_found";

/// Why a sync call failed: a fixed short code ([`SyncError::code`]) and a
/// line with no value in it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("this password manager is not supported yet")]
    NotYetImplemented,
    #[error("this password manager cannot run here: {0}")]
    Unavailable(String),
    #[error("the password manager is locked or signed out")]
    Locked,
    #[error("the operating system has not granted what the password manager needs")]
    NeedsPermission,
    #[error("the password manager refused the credential")]
    BadCredential,
    #[error("no such item upstream")]
    NotFound,
    #[error("the password manager does not write back")]
    ReadOnly,
    #[error("refused: {0}")]
    Invalid(String),
    /// It did not finish in time (a CLI waiting on a person, a hung call).
    #[error("the password manager did not answer in time")]
    TimedOut,
    #[error("the password manager failed: {0}")]
    Provider(String),
    /// Vaults the source's scope names (as it names them) that the credential
    /// opens none of by that name (`named`), and every vault it does open
    /// (`open`: one of them may be one named, called something else by now):
    /// nothing was read. In this process alone; on the wire, a `Provider`
    /// failure of the same detail.
    #[error("the password manager opens no vault the source names")]
    VaultsLost { named: Vec<String>, open: Vec<OpenVault> },
}

impl SyncError {
    /// A fixed code for a status token (`provider_locked`).
    pub fn code(&self) -> &'static str {
        match self {
            SyncError::NotYetImplemented => "not_yet_implemented",
            SyncError::Unavailable(_) => "provider_unavailable",
            SyncError::Locked => "provider_locked",
            SyncError::NeedsPermission => "needs_permission",
            SyncError::BadCredential => "bad_credential",
            SyncError::NotFound => "not_found",
            SyncError::ReadOnly => "read_only",
            SyncError::Invalid(_) => "invalid",
            SyncError::TimedOut => "timed_out",
            SyncError::Provider(_) | SyncError::VaultsLost { .. } => "provider_error",
        }
    }

    /// The fixed detail an `Invalid` or `Provider` refusal (or an
    /// `Unavailable` one) carries, when it is one (`op_edit_unsafe_passkeys`):
    /// what the owner is told and a node sends beside its code. Never a
    /// manager's own words: anything that is no fixed code is none.
    pub fn detail(&self) -> Option<&str> {
        match self {
            SyncError::Invalid(detail) | SyncError::Provider(detail) | SyncError::Unavailable(detail) => Some(detail.as_str()).filter(|detail| pill_proto::vault::error_code_ok(detail)),
            SyncError::VaultsLost { .. } => Some(SHARE_NOT_FOUND),
            _ => None,
        }
    }

    /// What a status tells of it: its fixed detail where it has one, else
    /// its code.
    pub fn status_code(&self) -> String {
        self.detail().unwrap_or(self.code()).to_owned()
    }

    /// Whether trying again cannot change it: the manager refuses the
    /// request itself (read only here, a request it cannot make, a manager
    /// not supported), not a passing state (locked, away, timed out). A
    /// write-back refused so is never tried again unasked.
    pub fn permanent(&self) -> bool {
        matches!(self, SyncError::ReadOnly | SyncError::Invalid(_) | SyncError::NotYetImplemented)
    }

    /// Whether one item's write-back meeting it says the next would too
    /// (locked, away, no more logins for now): a run of write-backs stops at
    /// it, the rest owed with no try of theirs spent. Not a credential or a
    /// permission refused: a manager says as much of the one item a service
    /// account may only read. Refused for them all, those end a batch before
    /// any item is tried ([`VaultSyncAdapter::push_batch`]'s own error).
    pub fn stops_batch(&self) -> bool {
        match self {
            SyncError::Unavailable(_) | SyncError::Locked | SyncError::TimedOut => true,
            SyncError::Provider(detail) => matches!(detail.as_str(), RATE_LIMITED | SERVER_UNREACHABLE),
            SyncError::NotYetImplemented | SyncError::NeedsPermission | SyncError::BadCredential | SyncError::NotFound | SyncError::ReadOnly | SyncError::Invalid(_) | SyncError::VaultsLost { .. } => false,
        }
    }

    /// An error read back from the wire: its code and, beside it, its
    /// fixed detail (a node's answer); a detail that is no fixed code is
    /// dropped.
    pub fn from_wire(code: &str, detail: Option<&str>) -> SyncError {
        let detail = detail.filter(|detail| pill_proto::vault::error_code_ok(detail)).map(str::to_owned);
        match (SyncError::from_code(code), detail) {
            (SyncError::Invalid(_), Some(detail)) => SyncError::Invalid(detail),
            (SyncError::Unavailable(_), Some(detail)) => SyncError::Unavailable(detail),
            (SyncError::Provider(_), Some(detail)) if code == "provider_error" => SyncError::Provider(detail),
            (err, _) => err,
        }
    }

    /// A code read back from the wire (a node's answer): its fixed error.
    pub fn from_code(code: &str) -> SyncError {
        match code {
            "not_yet_implemented" => SyncError::NotYetImplemented,
            "provider_unavailable" => SyncError::Unavailable(String::new()),
            "provider_locked" => SyncError::Locked,
            "needs_permission" => SyncError::NeedsPermission,
            "bad_credential" => SyncError::BadCredential,
            "not_found" => SyncError::NotFound,
            "read_only" => SyncError::ReadOnly,
            "invalid" => SyncError::Invalid(String::new()),
            "timed_out" => SyncError::TimedOut,
            // A code this side does not know is a provider's error, bare: its
            // detail, if any, rides apart (`from_wire`).
            _ => SyncError::Provider(String::new()),
        }
    }
}

/// The longest one call to a manager's CLI takes while it writes back.
pub const PUSH_CALL_MOST: Duration = Duration::from_secs(300);
/// The longest a manager's session takes to close once a batch is written.
pub const PUSH_CLOSE_MOST: Duration = Duration::from_secs(30);

/// Where a batch's answers go as each comes ([`VaultSyncAdapter::push_batch`]),
/// kept by who asked: a batch cut off part way still told what it wrote.
#[derive(Debug, Default)]
pub struct PushAnswers {
    told: Mutex<Vec<Result<PushOutcome, SyncError>>>,
    start_by: Option<Instant>,
    end_by: Option<Instant>,
}

impl PushAnswers {
    /// With no item begun after `start_by` (but the first), and none's calls
    /// lasting past `end_by`.
    pub fn within(start_by: Instant, end_by: Instant) -> PushAnswers {
        PushAnswers { told: Mutex::default(), start_by: Some(start_by), end_by: Some(end_by) }
    }

    /// The next item's answer, and whether to go on to the one after: not
    /// past an error the next would meet too ([`SyncError::stops_batch`]), nor
    /// once it is too late to begin one.
    pub fn tell(&self, answer: Result<PushOutcome, SyncError>) -> bool {
        let stops = answer.as_ref().is_err_and(SyncError::stops_batch);
        self.told.lock().unwrap_or_else(PoisonError::into_inner).push(answer);
        !stops && self.start_by.is_none_or(|by| Instant::now() < by)
    }

    /// When an item's calls end, whether or not they are done.
    pub fn end_by(&self) -> Option<Instant> {
        self.end_by
    }

    /// The answers so far, in the items' order.
    pub fn take(&self) -> Vec<Result<PushOutcome, SyncError>> {
        std::mem::take(&mut *self.told.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// One password manager's adapter: probe, pull, push and (optionally) a
/// live fetch. Every value it handles is wiped when it goes; a refusal
/// never carries one.
#[async_trait]
pub trait VaultSyncAdapter: Send + Sync {
    fn provider(&self) -> VaultProvider;

    fn capabilities(&self) -> ProviderCapabilities;

    /// Whether it writes back under these settings (the machine's own over
    /// the source's): a mode that only reads (a secrets-only CLI) never
    /// does, whatever the manager can. By default, as its capabilities say.
    fn writes_back(&self, _settings: &BTreeMap<String, String>) -> bool {
        self.capabilities().supports_writeback
    }

    /// Whether it changes an item that exists upstream (not only creates
    /// and deletes): asked before a change is kept here, so one the manager
    /// would refuse is refused at once, never kept and left to diverge. By
    /// default, whenever it writes back.
    fn edits_existing(&self, settings: &BTreeMap<String, String>) -> Result<(), SyncError> {
        if self.writes_back(settings) { Ok(()) } else { Err(SyncError::ReadOnly) }
    }

    /// Whether it takes this very change to an item that exists upstream,
    /// asked as [`VaultSyncAdapter::edits_existing`] is, before the change is
    /// kept here: a manager that writes some fields and not others refuses
    /// one it would never write, with the error its push would. `existing` is
    /// the item as kept here before the change, but for its urls: those are
    /// upstream's, as last known. `wanted` is the item as it would be kept, and
    /// `changed` the fields of it that are not as last synced. By default,
    /// whatever `edits_existing` says.
    fn check_writeback_edit(&self, settings: &BTreeMap<String, String>, _existing: &ExternalItem, _wanted: &ExternalItem, _changed: &BTreeSet<pill_proto::vault::ItemField>) -> Result<(), SyncError> {
        self.edits_existing(settings)
    }

    /// Whether it takes `wanted` as a new item, asked before one is owed
    /// (an item gone upstream, made there again). By default, whenever it
    /// writes back.
    fn check_writeback_create(&self, settings: &BTreeMap<String, String>, _wanted: &ExternalItem) -> Result<(), SyncError> {
        if self.writes_back(settings) { Ok(()) } else { Err(SyncError::ReadOnly) }
    }

    /// Whether the manager is installed, unlocked and permitted here: for
    /// the owner's guided setup.
    async fn probe(&self, ctx: &ProbeContext) -> ProbeResult;

    /// Read the source's items, normalized.
    async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError>;

    /// Write one item back, only while upstream's revision is still the
    /// request's `base_revision`; never silently over a newer one.
    async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError>;

    /// One source's write-backs in turn, as [`VaultSyncAdapter::push`] does
    /// each, every one's answer told as it comes and before the next begins
    /// ([`PushAnswers::tell`], which says when to stop: the rest were never
    /// tried). An error of its own is of no item: the manager could not be
    /// opened, and none was tried. By default a push each; a manager that
    /// signs in for every call does so once for them all.
    async fn push_batch(&self, reqs: &[PushRequest], answers: &PushAnswers) -> Result<(), SyncError> {
        push_each(self, reqs, answers).await;
        Ok(())
    }

    /// One item's values, fetched when used; by default not supported.
    async fn jit_fetch(&self, _req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        Err(SyncError::NotYetImplemented)
    }
}

/// Each of `reqs` pushed by itself, in order, for as long as `answers` says.
pub(crate) async fn push_each<A: VaultSyncAdapter + ?Sized>(adapter: &A, reqs: &[PushRequest], answers: &PushAnswers) {
    for req in reqs {
        if !answers.tell(adapter.push(req).await) {
            break;
        }
    }
}

/// The adapters by provider: every one of the seven, registered at start
/// ([`ProviderRegistry::with_defaults`]); one registered again replaces it.
pub struct ProviderRegistry {
    adapters: BTreeMap<VaultProvider, Box<dyn VaultSyncAdapter>>,
}

impl Default for ProviderRegistry {
    fn default() -> ProviderRegistry {
        ProviderRegistry::with_defaults()
    }
}

impl fmt::Debug for ProviderRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRegistry").field("providers", &self.adapters.keys().collect::<Vec<_>>()).finish()
    }
}

impl ProviderRegistry {
    /// None registered.
    pub fn empty() -> ProviderRegistry {
        ProviderRegistry { adapters: BTreeMap::new() }
    }

    /// Every provider's own adapter ([`providers::all`]).
    pub fn with_defaults() -> ProviderRegistry {
        let mut registry = ProviderRegistry::empty();
        for adapter in providers::all() {
            registry.register(adapter);
        }
        registry
    }

    /// Registers `adapter` for its provider, replacing the one there.
    pub fn register(&mut self, adapter: Box<dyn VaultSyncAdapter>) {
        self.adapters.insert(adapter.provider(), adapter);
    }

    pub fn get(&self, provider: VaultProvider) -> Option<&dyn VaultSyncAdapter> {
        self.adapters.get(&provider).map(|adapter| adapter.as_ref())
    }

    pub fn providers(&self) -> Vec<VaultProvider> {
        self.adapters.keys().copied().collect()
    }

    fn adapter(&self, provider: VaultProvider) -> Result<&dyn VaultSyncAdapter, SyncError> {
        self.get(provider).ok_or(SyncError::NotYetImplemented)
    }

    /// The provider's adapter, if it runs `on` this side: a hub-only
    /// manager's CLI is never started on a machine, nor a machine's own on
    /// the hub, whatever a source or an order says.
    fn adapter_on(&self, provider: VaultProvider, on: SyncLocality) -> Result<&dyn VaultSyncAdapter, SyncError> {
        let adapter = self.adapter(provider)?;
        if !adapter.capabilities().runs_at(on) {
            return Err(SyncError::Unavailable(match on {
                SyncLocality::Hub => "it syncs on the owner's machines, not on the hub".into(),
                SyncLocality::MachinePool => "it syncs on the hub, not on a machine".into(),
            }));
        }
        Ok(adapter)
    }

    /// Every registered provider (or one) probed here, in order. In a
    /// sandbox, a machine-local manager is told unavailable without being
    /// asked.
    pub async fn probe_all(&self, ctx: &ProbeContext, only: Option<VaultProvider>) -> Vec<ProbeResult> {
        let mut found = Vec::new();
        for (provider, adapter) in &self.adapters {
            if only.is_some_and(|only| only != *provider) {
                continue;
            }
            let caps = adapter.capabilities();
            let runs_here = if ctx.on_hub { caps.supports_hub_cloud } else { caps.supports_machine_local && !ctx.in_sandbox };
            if !runs_here {
                found.push(ProviderProbe { provider: *provider, state: ProbeState::Unavailable, detail: None, supports_writeback: caps.supports_writeback, node: None });
                continue;
            }
            found.push(adapter.probe(ctx).await);
        }
        found
    }

    /// A pull through the provider's adapter `on` the side this runs on
    /// (refused where the provider does not run), bounded: only items with a
    /// password or a TOTP key (nothing else is kept), each field held to its
    /// most ([`bounded`]), and the batch to [`PULL_ITEMS_MOST`] items and
    /// [`PULL_BYTES_MOST`] bytes, the rest left out (`truncated`, never
    /// `complete`).
    pub async fn pull(&self, on: SyncLocality, provider: VaultProvider, req: &PullRequest) -> Result<PullBatch, SyncError> {
        let batch = self.adapter_on(provider, on)?.pull(req).await?;
        Ok(bounded_for(batch, req.mode))
    }

    /// Whether `provider` writes back under `settings`
    /// ([`VaultSyncAdapter::writes_back`]); an unregistered one never does.
    pub fn writes_back(&self, provider: VaultProvider, settings: &BTreeMap<String, String>) -> bool {
        self.get(provider).is_some_and(|adapter| adapter.writes_back(settings))
    }

    /// A write-back through the provider's adapter `on` the side this runs
    /// on, refused as [`ProviderRegistry::pull`] is.
    pub async fn push(&self, on: SyncLocality, provider: VaultProvider, req: &PushRequest) -> Result<PushOutcome, SyncError> {
        let adapter = self.adapter_on(provider, on)?;
        if !adapter.writes_back(&req.settings) {
            return Err(SyncError::ReadOnly);
        }
        adapter.push(req).await
    }

    /// One source's write-backs through the provider's adapter `on` the side
    /// this runs on ([`VaultSyncAdapter::push_batch`]), refused as
    /// [`ProviderRegistry::push`] is.
    pub async fn push_batch(&self, on: SyncLocality, provider: VaultProvider, reqs: &[PushRequest], answers: &PushAnswers) -> Result<(), SyncError> {
        if reqs.is_empty() {
            return Ok(());
        }
        let adapter = self.adapter_on(provider, on)?;
        if reqs.iter().any(|req| !adapter.writes_back(&req.settings)) {
            for _ in reqs {
                answers.tell(Err(SyncError::ReadOnly));
            }
            return Ok(());
        }
        adapter.push_batch(reqs, answers).await
    }

    /// A live fetch through the provider's adapter `on` the side this runs
    /// on, refused as [`ProviderRegistry::pull`] is.
    pub async fn jit_fetch(&self, on: SyncLocality, provider: VaultProvider, req: &JitFetchRequest) -> Result<Zeroizing<ExternalItem>, SyncError> {
        let adapter = self.adapter_on(provider, on)?;
        if !adapter.capabilities().supports_jit {
            return Err(SyncError::NotYetImplemented);
        }
        adapter.jit_fetch(req).await
    }
}

/// The most items one pull carries.
pub const PULL_ITEMS_MOST: usize = pill_proto::vault::VAULT_PULL_ITEMS_MOST;
/// The most bytes of fields one pull carries: well within a line's frame.
pub const PULL_BYTES_MOST: usize = 6 * 1024 * 1024;
/// Each field's most, in bytes (a longer note is cut at a character).
pub const LABEL_BYTES_MOST: usize = 512;
pub const USERNAME_BYTES_MOST: usize = 1024;
pub const PASSWORD_BYTES_MOST: usize = 8 * 1024;
pub const URL_BYTES_MOST: usize = 2048;
pub const URLS_MOST: usize = 32;
pub const TOTP_BYTES_MOST: usize = 2048;
pub const NOTES_BYTES_MOST: usize = 16 * 1024;

fn cut(text: &mut String, most: usize) {
    if text.len() > most {
        let mut at = most;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        // The whole old buffer is wiped, not only its tail.
        let mut old = std::mem::take(text);
        *text = old[..at].to_owned();
        zeroize::Zeroize::zeroize(&mut old);
    }
}

/// Those of an item's `urls` that Pill keeps, normalized: a pull carries the
/// first [`URLS_MOST`] no longer than [`URL_BYTES_MOST`] ([`bounded`]), and
/// what reads as no web address (an app link) is left out of them.
pub fn urls_kept(urls: &[String]) -> impl Iterator<Item = String> + '_ {
    urls.iter().filter(|url| url.len() <= URL_BYTES_MOST).take(URLS_MOST).filter_map(|url| normalize_url(url))
}

/// An item's size as carried: its fields' bytes.
pub fn item_bytes(item: &ExternalItem) -> usize {
    item.external_id.len() + item.label.len() + item.username.len() + item.password.len() + item.urls.iter().map(String::len).sum::<usize>() + item.totp_uri.as_ref().map_or(0, String::len) + item.notes.as_ref().map_or(0, String::len) + item.external_hash.len() + item.vault.as_ref().map_or(0, String::len) + 64
}

/// An item's size as it goes on the wire: its JSON's bytes, escapes and
/// all (a control character in a note is six bytes there). The JSON is
/// wiped once measured.
pub fn item_wire_bytes(item: &ExternalItem) -> usize {
    match serde_json::to_vec(item) {
        Ok(json) => Zeroizing::new(json).len(),
        Err(_) => usize::MAX,
    }
}

/// An id's size as it goes on the wire, in a list of them.
fn id_wire_bytes(id: &str) -> usize {
    serde_json::to_string(id).map_or(usize::MAX, |json| json.len() + 1)
}

/// A batch held to its bounds: items with neither a password nor a TOTP
/// key dropped; each field cut or refused past its most (an item whose
/// password or TOTP key is too long to be one is dropped, an over-long url
/// left out, a long note cut); at most [`PULL_ITEMS_MOST`] items and
/// [`PULL_BYTES_MOST`] bytes, the rest left out and the batch marked
/// `truncated` and never `complete`. What is dropped is told by its id
/// ([`PullBatch::not_kept`]).
pub fn bounded(batch: PullBatch) -> PullBatch {
    bounded_for(batch, SyncMode::Mirror)
}

/// What a `jit_metadata` pull puts where a password, or a login's TOTP key,
/// would be: never a value, only that there is one. The hub seals its JIT
/// marker in its place, and the value is fetched when used
/// ([`VaultSyncAdapter::jit_fetch`]).
pub const JIT_PLACEHOLDER: &str = "pill:jit-metadata";

/// Wipes an item's values (its password, TOTP key and notes), leaving its
/// metadata and that it has them ([`JIT_PLACEHOLDER`]); one with a TOTP key
/// alone is told by its kind. Its revision stays: a write-back is checked
/// against it. Done twice, the same.
pub fn values_left_out(item: &mut ExternalItem) {
    use zeroize::Zeroize as _;
    let has_password = !item.password.is_empty();
    let has_totp = item.totp_uri.as_deref().is_some_and(|uri| !uri.trim().is_empty());
    item.password.zeroize();
    if let Some(mut uri) = item.totp_uri.take() {
        uri.zeroize();
    }
    if let Some(mut notes) = item.notes.take() {
        notes.zeroize();
    }
    if has_password {
        item.password = JIT_PLACEHOLDER.to_owned();
        item.totp_uri = has_totp.then(|| JIT_PLACEHOLDER.to_owned());
    } else if has_totp {
        item.kind = pill_proto::vault::SecretKind::Totp;
    }
}

/// Whether a pulled item is one the vault keeps: one with a password or a
/// TOTP key; for a `jit_metadata` pull (which reads no value), also a login
/// or a TOTP key told by its kind alone, its values fetched when used.
pub fn keeps(item: &ExternalItem, mode: SyncMode) -> bool {
    let has_totp = item.totp_uri.as_deref().is_some_and(|uri| !uri.trim().is_empty());
    if !item.password.is_empty() || has_totp {
        return true;
    }
    mode == SyncMode::JitMetadata && matches!(item.kind, pill_proto::vault::SecretKind::Password | pill_proto::vault::SecretKind::Totp)
}

/// [`bounded`] for a pull in `mode`: a `jit_metadata` one keeps a login or
/// a TOTP key with no value read ([`keeps`]), and carries no value on: most
/// managers' tools list a login's values beside its username and urls or not
/// at all, so those are wiped here, where every pull passes on the machine
/// that ran it, and again on the hub, for a machine from before this.
pub fn bounded_for(mut batch: PullBatch, mode: SyncMode) -> PullBatch {
    let items = std::mem::take(&mut batch.items);
    let mut kept = Vec::with_capacity(items.len().min(PULL_ITEMS_MOST));
    let mut bytes = 0usize;
    for mut item in items {
        // No id this long is ever kept, so none is looked for.
        if item.external_id.len() > LABEL_BYTES_MOST {
            continue;
        }
        if !keeps(&item, mode) || item.password.len() > PASSWORD_BYTES_MOST || item.totp_uri.as_ref().is_some_and(|uri| uri.len() > TOTP_BYTES_MOST) {
            let size = id_wire_bytes(&item.external_id);
            if bytes.saturating_add(size) > PULL_BYTES_MOST {
                batch.truncated = true;
                batch.complete = false;
                break;
            }
            bytes += size;
            batch.not_kept.push(std::mem::take(&mut item.external_id));
            continue;
        }
        cut(&mut item.label, LABEL_BYTES_MOST);
        cut(&mut item.username, USERNAME_BYTES_MOST);
        item.urls.retain(|url| url.len() <= URL_BYTES_MOST);
        item.urls.truncate(URLS_MOST);
        if let Some(notes) = item.notes.as_mut() {
            cut(notes, NOTES_BYTES_MOST);
        }
        if mode == SyncMode::JitMetadata {
            values_left_out(&mut item);
        }
        // Counted as it goes on the wire, so no escaping takes a batch past
        // a line's frame (VS-1R).
        let size = item_wire_bytes(&item);
        if kept.len() >= PULL_ITEMS_MOST || bytes.saturating_add(size) > PULL_BYTES_MOST {
            batch.truncated = true;
            batch.complete = false;
            break;
        }
        bytes += size;
        kept.push(item);
    }
    batch.items = kept;
    batch
}

/// Whether `item` is taken by `scope`: its vault among the named ones (or
/// none named), and its urls' hosts as the scope's domains allow.
pub fn scope_takes(scope: &VaultSourceScope, item: &ExternalItem) -> bool {
    // Named padded (` Work `), a vault is still the one named; a blank one
    // names none (never every vault).
    let named = |vault: &str| scope.vaults.iter().map(|v| v.trim()).any(|v| !v.is_empty() && v.eq_ignore_ascii_case(vault.trim()));
    if !scope.vaults.is_empty() && !item.vault.as_deref().is_some_and(named) {
        return false;
    }
    let hosts: Vec<String> = item.urls.iter().filter_map(|url| host_of(url)).collect();
    scope.takes_hosts(hosts.iter().map(String::as_str))
}

/// A live-fetch pull of `adapter`, through the registry as the hub and the
/// machines run one, carries none of `values`, and says of each item all
/// else that a mirror's pull of the same (`mirrored`) does.
#[cfg(test)]
pub(crate) async fn assert_live_pull_carries_no_value(adapter: impl VaultSyncAdapter + 'static, req: PullRequest, mirrored: &PullBatch, values: &[&str]) {
    let provider = adapter.provider();
    let mut registry = ProviderRegistry::empty();
    registry.register(Box::new(adapter));
    let live = registry.pull(SyncLocality::Hub, provider, &PullRequest { mode: SyncMode::JitMetadata, ..req }).await.unwrap();
    let said = |batch: &PullBatch| serde_json::to_string(&batch.items).unwrap();
    for value in values {
        assert!(said(mirrored).contains(value), "the premise: a mirror has `{value}`");
        assert!(!said(&live).contains(value), "{provider:?}: `{value}` in a live-fetch pull");
    }
    let metadata = |item: &ExternalItem| (item.external_id.clone(), item.label.clone(), item.username.clone(), item.urls.clone(), item.vault.clone(), item.external_hash.clone(), item.external_updated_at, item.totp_uri.is_some());
    assert_eq!(live.items.iter().map(metadata).collect::<Vec<_>>(), mirrored.items.iter().map(metadata).collect::<Vec<_>>(), "{provider:?}");
    assert!(live.items.iter().all(|item| item.password == JIT_PLACEHOLDER && item.notes.is_none()), "{provider:?}");
    assert_eq!(live.complete, mirrored.complete);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_provider_is_registered_and_a_refused_pull_has_a_code() {
        let registry = ProviderRegistry::with_defaults();
        assert_eq!(registry.providers(), VaultProvider::ALL.to_vec());
        let req = PullRequest { source_id: "vs_a".into(), ..Default::default() };
        for provider in VaultProvider::ALL {
            let adapter = registry.get(provider).expect("registered");
            assert_eq!(adapter.provider(), provider);
            let caps = adapter.capabilities();
            assert!(caps.supports_hub_cloud || caps.supports_machine_local, "{provider:?} runs somewhere");
        }
        let probed = registry.probe_all(&ProbeContext::here(false, true), None).await;
        assert_eq!(probed.len(), 7);
        for probe in &probed {
            let caps = registry.get(probe.provider).unwrap().capabilities();
            if caps.supports_machine_local {
                assert_eq!(probe.state, ProbeState::Unavailable, "{:?} in a sandbox", probe.provider);
            }
        }
        // Hermetic (VS-1R3 M5): no provider's own adapter is run here (each
        // would run its manager's CLI where one is installed); a provider
        // none is registered for is refused with a fixed code.
        let none = ProviderRegistry::empty();
        for provider in VaultProvider::ALL {
            assert_eq!(none.pull(SyncLocality::Hub, provider, &req).await.unwrap_err(), SyncError::NotYetImplemented);
            assert!(!none.writes_back(provider, &BTreeMap::new()));
        }
    }

    #[test]
    fn a_url_past_those_carried_is_pills_only_where_it_put_it_there() {
        let urls: Vec<String> = (0..URLS_MOST).map(|n| format!("https://h{n}.example/")).chain(["h0.example".into(), "https://mine.example/".into(), "https://theirs.example/".into()]).collect();
        let there: Vec<&str> = urls.iter().map(String::as_str).collect();
        let given = url_fingerprints(b"salt", &[&urls[1..2], &urls[..1], &urls[URLS_MOST + 1..URLS_MOST + 2]].concat());
        let had = UrlsHad { salt: b"salt", given: Some(&given) }.among(&there);
        let had: Vec<usize> = (0..there.len()).filter(|at| had[*at].is_some()).collect();
        assert_eq!(had, [0, 1, URLS_MOST + 1], "not another way of writing one carried");
        // Not noted: those a pull carries.
        let had = UrlsHad::default().among(&there);
        assert!(had[..URLS_MOST].iter().all(Option::is_some) && had[URLS_MOST..].iter().all(Option::is_none));
    }

    #[test]
    fn a_url_moves_up_to_no_immovable_place() {
        let mut urls: Vec<String> = (0..=URLS_MOST).map(|n| format!("https://h{n}.example/")).collect();
        let held: BTreeSet<String> = urls.iter().cloned().collect();
        let up = |urls: &[String], immovable| url_to_move_up(&urls.iter().map(String::as_str).collect::<Vec<_>>(), &held, immovable);
        assert_eq!(up(&urls, None), None, "every one carried is held, each once: none to give way");
        // One said again gives way, whether the immovable one is Pill's or not.
        urls[7] = "https://H0.example/".into();
        assert_eq!(up(&urls, Some(0)), Some((URLS_MOST, 7)), "what the immovable one says counts");
        urls[7] = "https://H1.example/".into();
        urls[0] = "cmd://ssh host".into();
        assert_eq!(up(&urls, Some(0)), Some((URLS_MOST, 7)));
        assert_eq!(up(&urls, None), Some((URLS_MOST, 0)), "one Pill does not hold first, where any may move");
        // None but the immovable one to give way.
        urls[7] = "https://h7.example/".into();
        assert_eq!(up(&urls, Some(0)), None);
    }

    #[test]
    fn a_jit_pull_keeps_a_login_or_a_totp_key_with_no_value_read() {
        let listed = |id: &str, kind: pill_proto::vault::SecretKind| {
            ExternalItem::new(id, "Listed").with(|i| {
                i.kind = kind;
                i.username = "alice".into();
                i.urls = vec!["https://example.com".into()];
            })
        };
        let items = || vec![listed("login", pill_proto::vault::SecretKind::Password), listed("totp", pill_proto::vault::SecretKind::Totp), listed("note", pill_proto::vault::SecretKind::Generic)];
        let jit = bounded_for(PullBatch { items: items(), complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() }, SyncMode::JitMetadata);
        assert_eq!(jit.items.iter().map(|i| i.external_id.as_str()).collect::<Vec<_>>(), ["login", "totp"], "no placeholder value needed; a note is still no login");
        assert!(jit.complete);
        let mirror = bounded(PullBatch { items: items(), complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() });
        assert!(mirror.items.is_empty(), "a mirror keeps values: none read is nothing to keep");
        // What is not kept is told by its id: it is there, not deleted.
        assert_eq!((jit.not_kept, mirror.not_kept), (vec!["note".to_owned()], vec!["login".to_owned(), "totp".to_owned(), "note".to_owned()]));
        // A JIT pull that read a TOTP key still keeps it (its `has_totp`).
        let with_totp = listed("t2", pill_proto::vault::SecretKind::Password).with(|i| i.totp_uri = Some("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP".into()));
        assert!(keeps(&with_totp, SyncMode::JitMetadata) && keeps(&with_totp, SyncMode::Mirror));
    }

    /// What was read all the same goes no further, whichever values an item
    /// has, and done again (on the hub, of a machine's pull) changes nothing.
    #[test]
    fn a_jit_pull_carries_no_value_that_was_read() {
        use pill_proto::vault::SecretKind;
        const TOTP: &str = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP";
        let item = |id: &str, password: &str, totp: Option<&str>| {
            ExternalItem::new(id, "Read").with(|i| {
                i.kind = SecretKind::Password;
                i.password = password.into();
                i.totp_uri = totp.map(str::to_owned);
                i.notes = Some("a private note".into());
                i.external_hash = "rev-1".into();
            })
        };
        let batch = |items| PullBatch { items, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() };
        let once = bounded_for(batch(vec![item("both", "hunter2", Some(TOTP)), item("password", "hunter2", None), item("code", "", Some(TOTP))]), SyncMode::JitMetadata);
        let seen = |batch: &PullBatch| batch.items.iter().map(|i| (i.external_id.clone(), i.kind, i.password.clone(), i.totp_uri.clone(), i.notes.clone(), i.external_hash.clone())).collect::<Vec<_>>();
        let there = JIT_PLACEHOLDER.to_owned();
        let expected = vec![
            ("both".to_owned(), SecretKind::Password, there.clone(), Some(there.clone()), None, "rev-1".to_owned()),
            ("password".to_owned(), SecretKind::Password, there, None, None, "rev-1".to_owned()),
            ("code".to_owned(), SecretKind::Totp, String::new(), None, None, "rev-1".to_owned()),
        ];
        assert_eq!(seen(&once), expected);
        assert_eq!(seen(&bounded_for(once.clone(), SyncMode::JitMetadata)), expected);
        assert_eq!(bounded(batch(vec![item("both", "hunter2", Some(TOTP))])).items[0].password, "hunter2", "a mirror's are kept");
    }

    #[test]
    fn a_refusals_fixed_detail_crosses_the_wire_and_permanent_ones_are_told() {
        let edit = SyncError::Invalid("op_edit_unsafe_passkeys".into());
        assert_eq!((edit.code(), edit.detail(), edit.status_code().as_str()), ("invalid", Some("op_edit_unsafe_passkeys"), "op_edit_unsafe_passkeys"));
        assert_eq!(SyncError::from_wire(edit.code(), edit.detail()), edit);
        let config = SyncError::Unavailable("service_device_unsupported_on_macos".into());
        assert_eq!(SyncError::from_wire(config.code(), config.detail()), config);
        let provider = SyncError::Provider("export_empty".into());
        assert_eq!(SyncError::from_wire(provider.code(), provider.detail()), provider);
        // A manager's own words are never a detail.
        let said = SyncError::Provider("Error: vault 'Work' not found; try again".into());
        assert_eq!((said.detail(), said.status_code().as_str()), (None, "provider_error"));
        assert_eq!(SyncError::from_wire("invalid", Some("not a code!")), SyncError::Invalid(String::new()));
        assert_eq!(SyncError::from_wire("provider_locked", Some("whatever")), SyncError::Locked, "a detail rides only on a refusal that has one");
        for err in [SyncError::ReadOnly, SyncError::NotYetImplemented, edit] {
            assert!(err.permanent(), "{err:?}");
        }
        for err in [SyncError::Unavailable(String::new()), SyncError::Locked, SyncError::TimedOut, SyncError::Provider(RATE_LIMITED.into()), SyncError::Provider(SERVER_UNREACHABLE.into())] {
            assert!(err.stops_batch() && SyncError::from_wire(err.code(), err.detail()).stops_batch(), "{err:?} is of the manager as a whole, told by a machine too");
        }
        for err in [SyncError::NeedsPermission, SyncError::BadCredential, SyncError::NotFound, SyncError::ReadOnly, SyncError::Invalid("external_id".into()), SyncError::Provider("bw_failed".into())] {
            assert!(!err.stops_batch(), "{err:?} is of one item");
        }
        for err in [SyncError::Locked, SyncError::TimedOut, SyncError::Unavailable(String::new()), SyncError::Provider(String::new()), SyncError::NotFound, SyncError::NeedsPermission, SyncError::BadCredential] {
            assert!(!err.permanent(), "{err:?}");
        }
    }

    /// VS-4R1 P2-1: a batch begins no item once it is late, the first aside,
    /// and what it wrote is told though it is cut off.
    #[tokio::test]
    async fn a_batch_stops_when_late_and_tells_what_it_wrote_when_cut_off() {
        let adapter = memory::MemoryAdapter::new(VaultProvider::OnePassword);
        let push = |label: &str, settings: &[(&str, &str)]| PushRequest {
            source_id: "vs_a".into(),
            op: WritebackOp::Upsert,
            item: ExternalItem::new("", label).with(|i| i.password = "pw".into()),
            base_revision: None,
            changed: Default::default(),
            urls_given: None,
            secrets: Default::default(),
            settings: settings.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect(),
        };
        let now = Instant::now();
        let late = PushAnswers::within(now, now + PUSH_CALL_MOST);
        let reqs: Vec<PushRequest> = ["One", "Two", "Three"].iter().map(|label| push(label, &[])).collect();
        adapter.push_batch(&reqs, &late).await.unwrap();
        assert_eq!(late.take().len(), 1, "never none: a slow manager still gets on");

        let reqs: Vec<PushRequest> = ["Four", "Five", "Hangs", "Six"].iter().map(|label| push(label, &[(memory::MEMORY_HANGS_ON, "Hangs")])).collect();
        let answers = PushAnswers::default();
        assert!(tokio::time::timeout(Duration::from_millis(100), adapter.push_batch(&reqs, &answers)).await.is_err());
        let told = answers.take();
        assert!(told.len() == 2 && told.iter().all(|one| matches!(one, Ok(PushOutcome::Applied { .. }))), "{told:?}");
    }

    #[tokio::test]
    async fn a_mode_that_only_reads_is_never_pushed_to() {
        struct ReadsInExport(memory::MemoryAdapter);
        #[async_trait]
        impl VaultSyncAdapter for ReadsInExport {
            fn provider(&self) -> VaultProvider {
                self.0.provider
            }
            fn capabilities(&self) -> ProviderCapabilities {
                self.0.capabilities()
            }
            fn writes_back(&self, settings: &BTreeMap<String, String>) -> bool {
                settings.get("mode").map(String::as_str) != Some("export")
            }
            async fn probe(&self, ctx: &ProbeContext) -> ProbeResult {
                self.0.probe(ctx).await
            }
            async fn pull(&self, req: &PullRequest) -> Result<PullBatch, SyncError> {
                self.0.pull(req).await
            }
            async fn push(&self, req: &PushRequest) -> Result<PushOutcome, SyncError> {
                self.0.push(req).await
            }
        }
        let inner = memory::MemoryAdapter::new(VaultProvider::ApplePasswords);
        let mut registry = ProviderRegistry::empty();
        registry.register(Box::new(ReadsInExport(inner.clone())));
        let export: BTreeMap<String, String> = [("mode".to_owned(), "export".to_owned())].into();
        assert!(!registry.writes_back(VaultProvider::ApplePasswords, &export) && registry.writes_back(VaultProvider::ApplePasswords, &BTreeMap::new()));
        let adapter = registry.get(VaultProvider::ApplePasswords).unwrap();
        assert_eq!(adapter.edits_existing(&export), Err(SyncError::ReadOnly));
        assert_eq!(adapter.edits_existing(&BTreeMap::new()), Ok(()));
        // By default, a change is taken as any is, whatever it changes.
        let (existing, wanted) = (ExternalItem::new("a", "A"), ExternalItem::new("a", "B").with(|i| i.notes = Some("a note".into())));
        let changed = BTreeSet::from(pill_proto::vault::ItemField::ALL);
        assert_eq!(adapter.check_writeback_edit(&BTreeMap::new(), &existing, &wanted, &changed), Ok(()));
        assert_eq!(adapter.check_writeback_edit(&export, &existing, &wanted, &changed), Err(SyncError::ReadOnly));
        assert_eq!(adapter.check_writeback_create(&BTreeMap::new(), &wanted), Ok(()));
        assert_eq!(adapter.check_writeback_create(&export, &wanted), Err(SyncError::ReadOnly));
        let push = PushRequest { source_id: "vs_a".into(), op: WritebackOp::Upsert, item: ExternalItem::new("", "New").with(|i| i.password = "pw".into()), base_revision: None, changed: BTreeSet::new(), urls_given: None, secrets: SourceSecrets::default(), settings: export };
        assert_eq!(registry.push(SyncLocality::MachinePool, VaultProvider::ApplePasswords, &push).await.unwrap_err(), SyncError::ReadOnly);
        assert_eq!(inner.vault.lock().unwrap().pushes, 0, "never reached the manager");
    }

    /// A provider is asked only where it runs: on the other side a pull, a
    /// push and a live fetch are refused before its adapter hears of them.
    #[tokio::test]
    async fn a_provider_is_never_asked_where_it_does_not_run() {
        use SyncLocality::{Hub, MachinePool};
        let hub_only = memory::MemoryAdapter::new(VaultProvider::Bitwarden).runs_only_at(Hub);
        let machine_only = memory::MemoryAdapter::new(VaultProvider::KeePassXc).runs_only_at(MachinePool);
        let mut registry = ProviderRegistry::empty();
        registry.register(Box::new(hub_only.clone()));
        registry.register(Box::new(machine_only.clone()));
        let pull = PullRequest { source_id: "vs_a".into(), ..Default::default() };
        let push = PushRequest { source_id: "vs_a".into(), op: WritebackOp::Upsert, item: ExternalItem::new("", "New").with(|i| i.password = "pw".into()), base_revision: None, changed: Default::default(), urls_given: None, secrets: Default::default(), settings: Default::default() };
        let fetch = JitFetchRequest { source_id: "vs_a".into(), external_id: "1".into(), vault: None, secrets: Default::default(), settings: Default::default() };
        for (adapter, here, elsewhere) in [(&hub_only, Hub, MachinePool), (&machine_only, MachinePool, Hub)] {
            let provider = adapter.provider;
            assert_eq!(registry.pull(elsewhere, provider, &pull).await.unwrap_err().code(), "provider_unavailable");
            assert_eq!(registry.push(elsewhere, provider, &push).await.unwrap_err().code(), "provider_unavailable");
            assert_eq!(registry.jit_fetch(elsewhere, provider, &fetch).await.unwrap_err().code(), "provider_unavailable");
            let asked = || {
                let vault = adapter.vault.lock().unwrap();
                (vault.pulls, vault.pushes)
            };
            assert_eq!(asked(), (0, 0), "{provider:?} was never asked");
            registry.pull(here, provider, &pull).await.unwrap();
            registry.push(here, provider, &push).await.unwrap();
            assert_eq!(asked(), (1, 1), "{provider:?} runs where it does");
        }
        // The hub-only CLIs, `bw` among them, as their own adapters say.
        let registry = ProviderRegistry::with_defaults();
        for provider in [VaultProvider::Bitwarden, VaultProvider::ProtonPass, VaultProvider::Keeper] {
            assert_eq!(registry.pull(MachinePool, provider, &pull).await.unwrap_err().code(), "provider_unavailable", "{provider:?}");
        }
    }

    #[test]
    fn a_pull_is_bounded_and_keeps_only_what_the_vault_keeps() {
        let login = |id: &str| ExternalItem::new(id, "L").with(|i| i.password = "pw".into());
        let note = ExternalItem::new("n", "A note").with(|i| i.notes = Some("text".into()));
        let long = ExternalItem::new("long", "L").with(|i| {
            i.password = "pw".into();
            i.notes = Some("é".repeat(20_000));
            i.urls = vec!["https://a.example".into(), format!("https://b.example/{}", "x".repeat(3000))];
        });
        let batch = bounded(PullBatch { items: vec![login("a"), note, long], complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() });
        assert_eq!(batch.items.len(), 2, "a note with no password or TOTP key is left out");
        assert!(batch.complete && !batch.truncated);
        assert_eq!(batch.not_kept, ["n"], "but told to be there");
        let cut = &batch.items[1];
        assert!(cut.notes.as_ref().unwrap().len() <= NOTES_BYTES_MOST && cut.urls.len() == 1);
        // So is one with a password too long to be one; an id too long is not.
        let over = |id: &str| ExternalItem::new(id, "L").with(|i| i.password = "x".repeat(PASSWORD_BYTES_MOST + 1));
        let batch = bounded(PullBatch { items: vec![over("over"), over(&"x".repeat(LABEL_BYTES_MOST + 1))], complete: true, ..Default::default() });
        assert!(batch.items.is_empty() && batch.complete);
        assert_eq!(batch.not_kept, ["over"]);
        // Their ids are within the batch's bytes too.
        let bare = (0..20_000).map(|n| ExternalItem::new(format!("{n:0>500}"), "Bare")).collect();
        let batch = bounded(PullBatch { items: bare, complete: true, ..Default::default() });
        assert!(batch.truncated && !batch.complete);
        assert!(batch.not_kept.iter().map(|id| id_wire_bytes(id)).sum::<usize>() <= PULL_BYTES_MOST);
        let many: Vec<ExternalItem> = (0..2000).map(|n| login(&n.to_string()).with(|i| i.notes = Some("x".repeat(4000)))).collect();
        let batch = bounded(PullBatch { items: many, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() });
        assert!(batch.truncated && !batch.complete, "past its bytes, the rest left out and never complete");
        assert!(batch.items.iter().map(item_wire_bytes).sum::<usize>() <= PULL_BYTES_MOST);
        // Control characters escape to six bytes each on the wire: counted so.
        let noisy: Vec<ExternalItem> = (0..200).map(|n| login(&n.to_string()).with(|i| i.notes = Some("\u{1}".repeat(NOTES_BYTES_MOST)))).collect();
        let raw: usize = noisy.iter().map(item_bytes).sum();
        assert!(raw < PULL_BYTES_MOST, "the raw bytes alone fit");
        let batch = bounded(PullBatch { items: noisy, complete: true, truncated: false, supports_writeback: None, vaults_listed: None, vaults_open: None, not_kept: Vec::new() });
        assert!(batch.truncated && batch.items.iter().map(item_wire_bytes).sum::<usize>() <= PULL_BYTES_MOST, "on the wire they do not");
    }

    #[test]
    fn error_codes_round_trip_and_never_carry_text() {
        for err in [SyncError::NotYetImplemented, SyncError::Locked, SyncError::NeedsPermission, SyncError::BadCredential, SyncError::NotFound, SyncError::ReadOnly, SyncError::TimedOut] {
            assert_eq!(SyncError::from_code(err.code()), err);
            assert!(pill_proto::vault::error_code_ok(err.code()));
        }
        assert!(pill_proto::vault::error_code_ok(SyncError::from_code("weird code; rm -rf").code()));
    }

    #[test]
    fn a_scope_takes_by_vault_and_domain() {
        let item = ExternalItem::new("1", "GitHub").with(|i| {
            i.vault = Some("Work".into());
            i.urls = vec!["https://github.com/login".into()];
        });
        assert!(scope_takes(&VaultSourceScope::default(), &item));
        assert!(scope_takes(&VaultSourceScope { vaults: vec!["work".into()], ..Default::default() }, &item));
        assert!(!scope_takes(&VaultSourceScope { vaults: vec!["Personal".into()], ..Default::default() }, &item));
        assert!(scope_takes(&VaultSourceScope { allow_domains: vec!["github.com".into()], ..Default::default() }, &item));
        assert!(!scope_takes(&VaultSourceScope { allow_domains: vec!["gitlab.com".into()], ..Default::default() }, &item));
        assert!(!scope_takes(&VaultSourceScope { deny_domains: vec!["github.com".into()], ..Default::default() }, &item));
        // A padded entry is the vault it names (VS-2E); a blank one names
        // none, never every vault.
        assert!(scope_takes(&VaultSourceScope { vaults: vec![" WORK ".into()], ..Default::default() }, &item));
        let padded = item.clone().with(|i| i.vault = Some(" Work\t".into()));
        assert!(scope_takes(&VaultSourceScope { vaults: vec!["work".into()], ..Default::default() }, &padded));
        assert!(!scope_takes(&VaultSourceScope { vaults: vec!["   ".into()], ..Default::default() }, &item));
        let bare = ExternalItem::new("2", "Wifi");
        assert!(!scope_takes(&VaultSourceScope { allow_domains: vec!["github.com".into()], ..Default::default() }, &bare), "no url: only when none are named");
    }
}
