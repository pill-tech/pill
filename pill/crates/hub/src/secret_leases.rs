//! Secret leases (NI-P3): one vault entry lent to one thread, for one host,
//! for a short time, once the member unlocked the vault in Inbox and said
//! yes to its `secret_lease` part.
//!
//! The record is authoritative for what a lease is (its id, binding, expiry
//! and status on the part, `hub.ask_secret_lease_status`), never for what
//! it lends. This registry, on [`crate::way_in::WayIn`], holds the binding
//! of each lease it admitted and, once a vault integration fetched it, its
//! sealed material: in memory alone, inside [`Sealed`], whose `Debug` says
//! `[REDACTED]` and whose bytes are zeroed when dropped (consumed, expired,
//! revoked, its vault locked or its ask withdrawn). A settled lease stays
//! as a tombstone until it would have expired, so it is never admitted
//! again. Nothing here is written to SQLite, an event, a transcript,
//! `tell_asker` or a log: the only way out is [`take_for_run`], which reads
//! the record again first, for the bound thread and host, before the lease
//! lapses, once.
//!
//! The owner's own commands (`integration.secret_lease_unlock`, `_lock`,
//! `_revoke`, [`command()`]) are held on the way in like the other unrecorded
//! integration commands: never written, never kept for a replay. Lock and
//! the minute's expiry sweep ([`sweep_expired`]) read the record, so they
//! end leases a restarted hub never admitted.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use pill_proto::integrations_exec::{INVALID_ARG, SECRET_LEASE_LOCK_COMMAND, SECRET_LEASE_REVOKE_COMMAND, SECRET_LEASE_UNLOCK_COMMAND};
use pill_proto::*;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::way_in::WayIn;

/// How long an unlock lasts when the screen does not say: five minutes.
pub const UNLOCK_DEFAULT_SECS: u32 = 300;
/// The shortest unlock a screen may ask for.
pub const UNLOCK_LEAST_SECS: u32 = 30;
/// The longest unlock a screen may ask for: five minutes, a vault opened
/// for one lease alone (NI-W4), never for a session.
pub const UNLOCK_MOST_SECS: u32 = 300;
/// How the member proved it was him on his device before unlocking.
pub const VERIFIED_VIA: &[&str] = LEASE_VERIFIED_VIA;
/// How many times a lock writes what the record still shows open before it
/// says it could not: a yes given as it runs takes a second.
const LOCK_PASSES: usize = 3;
/// How often the hub ends leases past their time.
pub const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// A lease's secret material, sealed: never printed, cloned or serialized,
/// and its whole buffer zeroed when dropped ([`Zeroizing`]).
pub struct Sealed(Zeroizing<Vec<u8>>);

impl Sealed {
    pub fn new(bytes: Vec<u8>) -> Sealed {
        Sealed(Zeroizing::new(bytes))
    }

    /// The bytes, for the run they are handed to alone.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Which vault a lease part draws on: its integration (lowercase) and the
/// profile it names, if any.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VaultScope {
    pub integration: String,
    pub profile: Option<IntegrationProfileId>,
}

impl VaultScope {
    pub fn of(integration: &str, profile: Option<&IntegrationProfileId>) -> VaultScope {
        VaultScope { integration: integration.trim().to_ascii_lowercase(), profile: profile.cloned() }
    }

    /// Whether locking this reaches `other`, failing closed: an integration
    /// locked reaches every profile of it; a profile locked reaches itself
    /// and the integration's leases that name no profile.
    pub fn covers(&self, other: &VaultScope) -> bool {
        self.integration == other.integration && (self.profile.is_none() || other.profile.is_none() || self.profile == other.profile)
    }
}

/// What a lease is bound to: exactly one ask's part, thread, vault entry
/// and host, until one time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseBinding {
    pub lease_id: String,
    pub ask: AskId,
    pub part: String,
    pub thread: ThreadId,
    pub vault: VaultScope,
    pub item_name: String,
    pub item_ref: Option<String>,
    pub target_host: String,
    pub env: Option<String>,
    pub expires_at: Millis,
}

/// Why a lease was not handed over. Never says what it lends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseRefusal {
    Unknown,
    WrongThread,
    WrongHost,
    Expired,
    Revoked,
    Used,
    Denied,
    /// Admitted again with another binding than the one kept.
    Rebound,
}

impl std::fmt::Display for LeaseRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LeaseRefusal::Unknown => "no such lease",
            LeaseRefusal::WrongThread => "the lease is another thread's",
            LeaseRefusal::WrongHost => "the lease is for another host",
            LeaseRefusal::Expired => "the lease has expired",
            LeaseRefusal::Revoked => "the lease was revoked",
            LeaseRefusal::Used => "the lease was used already",
            LeaseRefusal::Denied => "the lease was denied",
            LeaseRefusal::Rebound => "the lease is bound otherwise",
        })
    }
}

impl LeaseRefusal {
    pub(crate) fn of(status: SecretLeaseStatus) -> LeaseRefusal {
        match status {
            SecretLeaseStatus::Used => LeaseRefusal::Used,
            SecretLeaseStatus::Expired => LeaseRefusal::Expired,
            SecretLeaseStatus::Revoked => LeaseRefusal::Revoked,
            SecretLeaseStatus::Denied => LeaseRefusal::Denied,
            SecretLeaseStatus::Pending | SecretLeaseStatus::Active => LeaseRefusal::Unknown,
        }
    }
}

struct Lease {
    binding: LeaseBinding,
    status: SecretLeaseStatus,
    sealed: Option<Sealed>,
}

/// A vault open now: until when, which unlock opened it
/// ([`SecretLeaseRegistry::generation`]) and, for a vault opened per lease
/// (NI-W4), the one part it was opened for.
#[derive(Clone, Debug)]
struct Unlock {
    until: Millis,
    generation: u64,
    part: Option<(AskId, String)>,
}

#[derive(Default)]
struct Inner {
    /// Live leases and, until they would have expired, settled ones.
    leases: HashMap<String, Lease>,
    /// Each vault's unlock.
    unlocked: HashMap<VaultScope, Unlock>,
    /// The last unlock begun or lock asked of each vault, as a number that
    /// only grows: what an unlock or a read began under tells it whether
    /// anything opened or locked the vault since.
    generations: HashMap<VaultScope, u64>,
    last_generation: u64,
    /// Each vault's turn (NI-W4), by the profile it is kept under: held
    /// while its machine opens it, reads it or locks it again.
    turns: HashMap<VaultScope, Arc<tokio::sync::Mutex<()>>>,
    /// Each lease whose item is being read from its vault now: told `true`
    /// once the read ended, sealed or not (NI-W4).
    fetching: HashMap<String, tokio::sync::watch::Sender<bool>>,
}

/// The hub's leases and vault unlocks: in memory alone.
#[derive(Default)]
pub struct SecretLeaseRegistry {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for SecretLeaseRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.lock();
        f.debug_struct("SecretLeaseRegistry").field("leases", &inner.leases.len()).field("unlocked", &inner.unlocked.len()).finish()
    }
}

impl SecretLeaseRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A vault unlocked until `until`, for every part of it.
    pub fn unlock_vault(&self, vault: &VaultScope, until: Millis) {
        let mut inner = self.lock();
        let generation = inner.moved_on(vault);
        inner.unlocked.insert(vault.clone(), Unlock { until, generation, part: None });
    }

    /// An unlock of a vault opened per lease (NI-W4) begins: whatever was
    /// open of it is forgotten, as its machine drops it. The generation it
    /// opens under ([`Self::opened`]).
    pub fn begin_unlock(&self, vault: &VaultScope) -> u64 {
        let mut inner = self.lock();
        inner.unlocked.retain(|kept, _| !vault.covers(kept));
        inner.moved_on(vault)
    }

    /// A vault its machine opened, for one part alone: false, and nothing
    /// kept, when it was locked or opened again since `generation` began.
    pub fn opened(&self, vault: &VaultScope, generation: u64, until: Millis, ask: &AskId, part: &str) -> bool {
        let mut inner = self.lock();
        if inner.generation(vault) != generation {
            return false;
        }
        inner.unlocked.insert(vault.clone(), Unlock { until, generation, part: Some((ask.clone(), part.to_owned())) });
        true
    }

    /// The generation a vault is at: the last unlock begun or lock asked of
    /// it, or of a scope that reaches it ([`VaultScope::covers`]). 0 when
    /// neither was since the hub started.
    pub fn generation(&self, vault: &VaultScope) -> u64 {
        self.lock().generation(vault)
    }

    /// The unlock of `generation` alone forgotten, its leases left as they
    /// are: it locked again once its one item was read. One opened since is
    /// left as it is.
    pub fn forget_unlock(&self, vault: &VaultScope, generation: u64) {
        self.lock().unlocked.retain(|kept, unlock| !(vault.covers(kept) && unlock.generation == generation));
    }

    /// The unlock opened for one part forgotten: whether there was one.
    pub fn forget_unlock_of(&self, vault: &VaultScope, ask: &AskId, part: &str) -> bool {
        let mut inner = self.lock();
        let before = inner.unlocked.len();
        inner.unlocked.retain(|kept, unlock| !(vault.covers(kept) && unlock.part.as_ref().is_some_and(|(a, p)| a == ask && p == part)));
        inner.unlocked.len() != before
    }

    /// Whether a vault is open now for something other than this part.
    pub fn opened_for_another(&self, vault: &VaultScope, ask: &AskId, part: &str, now: Millis) -> bool {
        self.lock().unlocked.iter().any(|(kept, unlock)| vault.covers(kept) && unlock.until > now && !unlock.part.as_ref().is_some_and(|(a, p)| a == ask && p == part))
    }

    /// Whether a vault is open now, for any part.
    pub fn is_open(&self, vault: &VaultScope, now: Millis) -> bool {
        self.lock().unlocked.iter().any(|(kept, unlock)| vault.covers(kept) && unlock.until > now)
    }

    /// A vault's turn, by the very profile it is kept under.
    pub fn turn(&self, vault: &VaultScope) -> Arc<tokio::sync::Mutex<()>> {
        self.lock().turns.entry(vault.clone()).or_default().clone()
    }

    /// The read in flight of any item of a vault, to wait on.
    pub fn vault_fetch(&self, vault: &VaultScope) -> Option<tokio::sync::watch::Receiver<bool>> {
        let inner = self.lock();
        inner.fetching.iter().find(|(lease, _)| inner.leases.get(*lease).is_some_and(|lease| vault.covers(&lease.binding.vault))).map(|(_, done)| done.subscribe())
    }

    /// A lease's item read from its vault from now: true when it is live,
    /// nothing is sealed for it and no read is in flight (then registered,
    /// so a run taking it waits, [`Self::fetch_waiter`]).
    pub fn begin_fetch(&self, lease_id: &str) -> bool {
        let mut inner = self.lock();
        let live = inner.leases.get(lease_id).is_some_and(|lease| lease.status == SecretLeaseStatus::Active && lease.sealed.is_none());
        if !live || inner.fetching.contains_key(lease_id) {
            return false;
        }
        inner.fetching.insert(lease_id.to_owned(), tokio::sync::watch::channel(false).0);
        true
    }

    /// A lease's read ended: whoever waits on it is told.
    pub fn end_fetch(&self, lease_id: &str) {
        if let Some(done) = self.lock().fetching.remove(lease_id) {
            done.send_replace(true);
        }
    }

    /// The read in flight for a lease's item, if any, to wait on.
    pub fn fetch_waiter(&self, lease_id: &str) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.lock().fetching.get(lease_id).map(tokio::sync::watch::Sender::subscribe)
    }

    /// Until when exactly this vault is unlocked, if it is now.
    pub fn vault_unlocked_until(&self, vault: &VaultScope, now: Millis) -> Option<Millis> {
        self.lock().unlocked.get(vault).map(|unlock| unlock.until).filter(|until| *until > now)
    }

    /// A vault locked now ([`VaultScope::covers`]): its unlocks forgotten,
    /// and every live lease it reaches revoked, its material dropped. The
    /// bindings revoked.
    pub fn lock_vault(&self, vault: &VaultScope) -> Vec<LeaseBinding> {
        let mut inner = self.lock();
        inner.unlocked.retain(|kept, _| !vault.covers(kept));
        inner.moved_on(vault);
        let mut revoked = Vec::new();
        for lease in inner.leases.values_mut() {
            if vault.covers(&lease.binding.vault) && !lease.status.is_settled() {
                lease.status = SecretLeaseStatus::Revoked;
                lease.sealed = None;
                revoked.push(lease.binding.clone());
            }
        }
        revoked
    }

    /// A lease the member's yes lent, kept live until it lapses. Taken again
    /// with the same binding while live, nothing changes; with another, or
    /// once it ended (its tombstone), refused.
    pub fn admit(&self, binding: LeaseBinding, now: Millis) -> Result<(), LeaseRefusal> {
        let mut inner = self.lock();
        if let Some(kept) = inner.leases.get(&binding.lease_id) {
            if kept.status.is_settled() {
                return Err(LeaseRefusal::of(kept.status));
            }
            return if kept.binding == binding { Ok(()) } else { Err(LeaseRefusal::Rebound) };
        }
        let status = if binding.expires_at <= now { SecretLeaseStatus::Expired } else { SecretLeaseStatus::Active };
        inner.leases.insert(binding.lease_id.clone(), Lease { binding, status, sealed: None });
        if status == SecretLeaseStatus::Expired {
            return Err(LeaseRefusal::Expired);
        }
        Ok(())
    }

    /// The material a vault integration fetched for a live lease, sealed
    /// until its run takes it. Refused (and dropped) for one not live.
    pub fn seal(&self, lease_id: &str, sealed: Sealed, now: Millis) -> Result<(), LeaseRefusal> {
        let mut inner = self.lock();
        let lease = inner.leases.get_mut(lease_id).ok_or(LeaseRefusal::Unknown)?;
        expire_one(lease, now);
        if lease.status != SecretLeaseStatus::Active {
            return Err(LeaseRefusal::of(lease.status));
        }
        lease.sealed = Some(sealed);
        Ok(())
    }

    /// The material of a lease, for exactly its thread and host, while it
    /// lasts, once: the lease is `used` after, and nothing of it is kept.
    /// A lease past its time is `expired` here and its material dropped.
    /// `Ok(None)`: taken, though no material was sealed for it. The record
    /// is not read here: [`take_for_run`] reads it first.
    pub fn take_sealed_for_run(&self, lease_id: &str, thread: &ThreadId, target_host: &str, now: Millis) -> Result<Option<Sealed>, LeaseRefusal> {
        let taken = self.take_all_sealed_for_run(&[(lease_id, target_host)], thread, now).map_err(|(_, refusal)| refusal)?;
        Ok(taken.into_iter().next().flatten())
    }

    /// [`Self::take_sealed_for_run`] for every lease a run names (each with
    /// its host), all of them or none: one refused, by its place in
    /// `wanted`, leaves every other as it was.
    pub fn take_all_sealed_for_run(&self, wanted: &[(&str, &str)], thread: &ThreadId, now: Millis) -> Result<Vec<Option<Sealed>>, (usize, LeaseRefusal)> {
        let mut inner = self.lock();
        for (at, (lease_id, target_host)) in wanted.iter().enumerate() {
            inner.may_take(lease_id, thread, target_host, now).map_err(|refusal| (at, refusal))?;
            if wanted[..at].iter().any(|(earlier, _)| earlier == lease_id) {
                return Err((at, LeaseRefusal::Used));
            }
        }
        Ok(wanted
            .iter()
            .map(|(lease_id, _)| {
                let lease = inner.leases.get_mut(*lease_id)?;
                lease.status = SecretLeaseStatus::Used;
                lease.sealed.take()
            })
            .collect())
    }

    /// Whether a run of `thread` may take a lease now, with nothing taken.
    pub fn may_take(&self, lease_id: &str, thread: &ThreadId, target_host: &str, now: Millis) -> Result<(), LeaseRefusal> {
        self.lock().may_take(lease_id, thread, target_host, now)
    }

    /// A lease ended now; its binding, if it was live. Unknown here, its
    /// tombstone is kept so it is never admitted after.
    pub fn revoke(&self, lease_id: &str) -> Option<LeaseBinding> {
        let mut inner = self.lock();
        let lease = inner.leases.get_mut(lease_id)?;
        if lease.status.is_settled() {
            return None;
        }
        lease.status = SecretLeaseStatus::Revoked;
        lease.sealed = None;
        Some(lease.binding.clone())
    }

    /// Ends a lease the record says ended: kept as a tombstone with that
    /// status, so it is never admitted again, its material dropped.
    pub fn settle(&self, binding: LeaseBinding, status: SecretLeaseStatus) {
        let mut inner = self.lock();
        let lease = inner.leases.entry(binding.lease_id.clone()).or_insert(Lease { binding, status, sealed: None });
        if !lease.status.is_settled() {
            lease.status = status;
        }
        lease.sealed = None;
    }

    /// Every live lease of an ask, revoked (its ask withdrawn).
    pub fn revoke_ask(&self, ask: &AskId) -> Vec<LeaseBinding> {
        let mut inner = self.lock();
        let mut revoked = Vec::new();
        for lease in inner.leases.values_mut() {
            if &lease.binding.ask == ask && !lease.status.is_settled() {
                lease.status = SecretLeaseStatus::Revoked;
                lease.sealed = None;
                revoked.push(lease.binding.clone());
            }
        }
        revoked
    }

    /// Every live lease past its time, expired now (material dropped); and
    /// every lease settled and past its time, and every unlock run out,
    /// forgotten: what the registry holds stays bounded.
    pub fn expire(&self, now: Millis) -> Vec<LeaseBinding> {
        let mut inner = self.lock();
        let mut expired = Vec::new();
        for lease in inner.leases.values_mut() {
            if lease.status == SecretLeaseStatus::Active && lease.binding.expires_at <= now {
                expire_one(lease, now);
                expired.push(lease.binding.clone());
            }
        }
        inner.leases.retain(|_, lease| !(lease.status.is_settled() && lease.binding.expires_at <= now));
        inner.unlocked.retain(|_, unlock| unlock.until > now);
        expired
    }

    /// Where a lease stands, if the registry holds it.
    pub fn status(&self, lease_id: &str) -> Option<SecretLeaseStatus> {
        self.lock().leases.get(lease_id).map(|lease| lease.status)
    }

    /// Its binding, if the registry holds it.
    pub fn binding(&self, lease_id: &str) -> Option<LeaseBinding> {
        self.lock().leases.get(lease_id).map(|lease| lease.binding.clone())
    }

    /// Whether material is sealed for a lease now.
    pub fn is_sealed(&self, lease_id: &str) -> bool {
        self.lock().leases.get(lease_id).is_some_and(|lease| lease.sealed.is_some())
    }

    /// Forgets everything held, as a hub started again holds nothing: for
    /// tests of what the record alone still ends.
    #[doc(hidden)]
    pub fn forget_all(&self) {
        let mut inner = self.lock();
        inner.leases.clear();
        inner.unlocked.clear();
        inner.generations.clear();
    }

    /// How many leases it holds, live or tombstoned.
    pub fn len(&self) -> usize {
        self.lock().leases.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Whether `named` is the very host a lease is bound to. One address, one
/// form: a host written another way (its case, an IPv6 address in full) is
/// the same host; one that is no host, never.
pub(crate) fn same_host(binding: &LeaseBinding, named: &str) -> bool {
    target_host_checked(named).is_some_and(|host| host == binding.target_host)
}

impl Inner {
    fn generation(&self, vault: &VaultScope) -> u64 {
        self.generations.iter().filter(|(kept, _)| vault.covers(kept)).map(|(_, at)| *at).max().unwrap_or(0)
    }

    /// A vault opened or locked anew: its next generation.
    fn moved_on(&mut self, vault: &VaultScope) -> u64 {
        self.last_generation += 1;
        self.generations.insert(vault.clone(), self.last_generation);
        self.last_generation
    }

    fn may_take(&mut self, lease_id: &str, thread: &ThreadId, target_host: &str, now: Millis) -> Result<(), LeaseRefusal> {
        let lease = self.leases.get_mut(lease_id).ok_or(LeaseRefusal::Unknown)?;
        expire_one(lease, now);
        if lease.status != SecretLeaseStatus::Active {
            return Err(LeaseRefusal::of(lease.status));
        }
        if &lease.binding.thread != thread {
            return Err(LeaseRefusal::WrongThread);
        }
        if !same_host(&lease.binding, target_host) {
            return Err(LeaseRefusal::WrongHost);
        }
        Ok(())
    }
}

fn expire_one(lease: &mut Lease, now: Millis) {
    if lease.status == SecretLeaseStatus::Active && lease.binding.expires_at <= now {
        lease.status = SecretLeaseStatus::Expired;
        lease.sealed = None;
    }
}

/// The binding of a `secret_lease` part as the record keeps it, whatever
/// its status, for a thread's ask.
fn binding_of(ask: &Ask, part: &Part) -> Option<LeaseBinding> {
    let thread = ask.thread.as_ref()?;
    match &part.spec {
        PartSpec::SecretLease { vault_integration, item_name, target_host, vault_profile_id, item_ref, env, lease_id: Some(lease_id), lease_expires_at: Some(expires_at), .. } => Some(LeaseBinding {
            lease_id: lease_id.clone(),
            ask: ask.id.clone(),
            part: part.id.clone(),
            thread: thread.clone(),
            vault: VaultScope::of(vault_integration, vault_profile_id.as_ref()),
            item_name: item_name.clone(),
            item_ref: item_ref.clone(),
            // Canonical, one kept before IPv6 was made so too.
            target_host: target_host_checked(target_host).unwrap_or_else(|| target_host.trim().to_ascii_lowercase()),
            env: env.clone(),
            expires_at: *expires_at,
        }),
        _ => None,
    }
}

/// Whether the record holds a part's lease live: its ask not withdrawn,
/// the part asked now and answered yes by the member himself (never a yes a
/// Hive or the owner's assistant gave for him, nor one that lapsed), its
/// lease active and unexpired.
fn live_in_record(ask: &Ask, part: &Part, now: Millis) -> bool {
    ask.state != AskState::Withdrawn
        && ask.part_is_active(&part.id)
        && part.answer.as_ref().is_some_and(|given| matches!(given.value, AnswerValue::Yes) && pill_record::ask_answer_members_own(given).is_some() && given.lapsed.is_none())
        && matches!(&part.spec, PartSpec::SecretLease { lease_status: Some(SecretLeaseStatus::Active), lease_expires_at: Some(at), .. } if *at > now)
}

/// Whether a vault may be unlocked for a part: unanswered, on an open ask,
/// or on an answered one that still asks it (its late yes is taken, as the
/// record takes any). Never on a withdrawn ask.
pub(crate) fn takes_unlock(ask: &Ask, part: &Part) -> bool {
    part.answer.is_none()
        && match ask.state {
            AskState::Open => true,
            AskState::Answered => ask.part_is_active(&part.id),
            AskState::Withdrawn => false,
        }
}

/// The binding of each lease an ask's yes lent and the record holds live
/// ([`live_in_record`]): none of a withdrawn ask, nor of a part no longer
/// asked.
pub fn bindings_of(ask: &Ask, now: Millis) -> Vec<LeaseBinding> {
    ask.parts.iter().filter(|part| live_in_record(ask, part, now)).filter_map(|part| binding_of(ask, part)).collect()
}

async fn ask_row(way: &WayIn, ask: &AskId) -> Option<Ask> {
    let id = ask.clone();
    way.record.read(move |store| store.find::<Ask>(id.as_str())).await.ok().flatten()
}

/// An ask as the record keeps it, for the vault leases' orchestration.
pub(crate) async fn ask_of(way: &WayIn, ask: &AskId) -> Option<Ask> {
    ask_row(way, ask).await
}

/// Admits every lease `ask`'s yeses lent that the record holds live. Safe
/// to call again: an admitted lease stays as it is, an ended one ended.
pub async fn admit_answered(way: &WayIn, ask: &AskId) -> Vec<String> {
    let Some(row) = ask_row(way, ask).await else { return Vec::new() };
    let now = way.clock.now();
    let mut admitted = Vec::new();
    for binding in bindings_of(&row, now) {
        let lease = binding.lease_id.clone();
        if way.secret_leases.admit(binding, now).is_ok() {
            admitted.push(lease);
        }
    }
    admitted
}

/// What the registry hears from the record's writer: an answer given (its
/// lease admitted) or an ask withdrawn (its leases ended at once).
enum Heard {
    Answered(AskId),
    Withdrawn(AskId),
}

/// Admits the lease of each answer given on an ask, and drops the leases
/// of each ask withdrawn, as the record's writer tells it: only the ask's
/// id is handed on.
pub fn listen(way: &Arc<WayIn>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Heard>();
    way.record.subscribe(move |events| {
        for event in events {
            if event.row.kind != RowKind::Ask {
                continue;
            }
            let Ok(ask) = event.row.id.parse::<AskId>() else { continue };
            let heard = match event.kind {
                EventKind::AskPartAnswered => Heard::Answered(ask),
                EventKind::AskWithdrawn => Heard::Withdrawn(ask),
                _ => continue,
            };
            let _ = tx.send(heard);
        }
    });
    let weak = Arc::downgrade(way);
    tokio::spawn(async move {
        while let Some(heard) = rx.recv().await {
            let Some(way) = weak.upgrade() else { return };
            match heard {
                // Admitted, and a vault's one item read now (NI-W4): the
                // vault locked again right after.
                Heard::Answered(ask) => {
                    crate::integrations::vault_lease::fulfil(&way, &ask).await;
                }
                // Its leases ended, and a vault opened for it locked again.
                Heard::Withdrawn(ask) => {
                    crate::integrations::vault_lease::withdrawn(&way, &ask).await;
                }
            }
        }
    });
}

/// The lease a run is handed. The record is read again first: the lease is
/// handed only while its ask is not withdrawn, its part is asked and
/// answered yes, and its lease is the one named, active and unexpired; the
/// ask named is the lease's own. Admitted from the record when the
/// registry does not hold it yet (the answer's listener has not run, or
/// the hub started again). The lease is `used` after, on its own part.
pub async fn take_for_run(way: &WayIn, ask: &AskId, lease_id: &str, thread: &ThreadId, target_host: &str) -> Result<Option<Sealed>, LeaseRefusal> {
    let taken = take_all_for_run(way, thread, &[(ask, lease_id, target_host)]).await?;
    Ok(taken.into_iter().next().flatten())
}

/// [`take_for_run`] for every lease a run names (its ask, its id, its host):
/// each checked against the record before any is taken, then all taken at
/// once or none ([`SecretLeaseRegistry::take_all_sealed_for_run`]).
pub async fn take_all_for_run(way: &WayIn, thread: &ThreadId, wanted: &[(&AskId, &str, &str)]) -> Result<Vec<Option<Sealed>>, LeaseRefusal> {
    let mut bindings = Vec::with_capacity(wanted.len());
    for (ask, lease_id, target_host) in wanted {
        bindings.push(check_for_run(way, ask, lease_id, thread, target_host).await?);
    }
    let named: Vec<(&str, &str)> = wanted.iter().map(|(_, lease_id, host)| (*lease_id, *host)).collect();
    match way.secret_leases.take_all_sealed_for_run(&named, thread, way.clock.now()) {
        Ok(taken) => {
            for binding in &bindings {
                status_sent(way, binding, SecretLeaseStatus::Used).await;
            }
            Ok(taken)
        }
        Err((at, refusal)) => {
            if refusal == LeaseRefusal::Expired {
                status_sent(way, &bindings[at], SecretLeaseStatus::Expired).await;
            }
            Err(refusal)
        }
    }
}

/// A lease a run names, checked against the record with nothing taken: its
/// binding. One the record ended is ended here too.
async fn check_for_run(way: &WayIn, ask: &AskId, lease_id: &str, thread: &ThreadId, target_host: &str) -> Result<LeaseBinding, LeaseRefusal> {
    // A vault's item read first, or its read in flight waited for (NI-W4).
    crate::integrations::vault_lease::ready(way, ask, lease_id).await;
    if way.secret_leases.status(lease_id).is_none() {
        admit_answered(way, ask).await;
    }
    let binding = way.secret_leases.binding(lease_id).ok_or(LeaseRefusal::Unknown)?;
    if &binding.ask != ask {
        return Err(LeaseRefusal::Unknown);
    }
    live_still(way, &binding).await?;
    // A vault's item not read by now (NI-W4) is never spent as used without
    // its value: the lease ends, revoked.
    let own = &binding.thread == thread && same_host(&binding, target_host);
    if own && crate::integrations::vault_lease::is_lease_vault(&binding.vault) && way.secret_leases.status(lease_id) == Some(SecretLeaseStatus::Active) && !way.secret_leases.is_sealed(lease_id) {
        settle(way, binding.clone(), SecretLeaseStatus::Revoked);
        let _ = send_status(way, lease_status_of(&binding, SecretLeaseStatus::Revoked)).await;
        return Err(LeaseRefusal::Revoked);
    }
    Ok(binding)
}

/// Whether the record holds a lease live still ([`live_in_record`]), its
/// vault never read. One it ended (revoked, used, expired, withdrawn) is
/// ended in the registry too, its material dropped.
pub(crate) async fn live_still(way: &WayIn, binding: &LeaseBinding) -> Result<(), LeaseRefusal> {
    let now = way.clock.now();
    let row = ask_row(way, &binding.ask).await.ok_or(LeaseRefusal::Unknown)?;
    let part = row.part(&binding.part).ok_or(LeaseRefusal::Unknown)?;
    let named = matches!(&part.spec, PartSpec::SecretLease { lease_id: Some(id), .. } if *id == binding.lease_id);
    if !named {
        return Err(LeaseRefusal::Unknown);
    }
    if !live_in_record(&row, part, now) {
        let ended = match &part.spec {
            PartSpec::SecretLease { lease_status: Some(status), .. } if status.is_settled() => *status,
            PartSpec::SecretLease { lease_expires_at: Some(at), .. } if *at <= now => SecretLeaseStatus::Expired,
            _ => SecretLeaseStatus::Revoked,
        };
        settle(way, binding.clone(), ended);
        return Err(LeaseRefusal::of(ended));
    }
    Ok(())
}

/// Whether a run of `thread` could take a lease now, its item read: checked
/// as [`take_for_run`] checks it, with nothing taken.
pub(crate) async fn could_take(way: &WayIn, ask: &AskId, lease_id: &str, thread: &ThreadId, target_host: &str) -> Result<(), LeaseRefusal> {
    check_for_run(way, ask, lease_id, thread, target_host).await?;
    way.secret_leases.may_take(lease_id, thread, target_host, way.clock.now())
}

/// Ends a lease in the registry ([`SecretLeaseRegistry::settle`]), and lets
/// go of the job it was held for, if any.
pub(crate) fn settle(way: &WayIn, binding: LeaseBinding, status: SecretLeaseStatus) {
    unstage(way, [binding.lease_id.as_str()]);
    way.secret_leases.settle(binding, status);
}

/// Leases that ended are held for no job any more
/// ([`crate::jobs::Jobs::unstage_leases`]).
pub(crate) fn unstage<'a>(way: &WayIn, leases: impl IntoIterator<Item = &'a str>) {
    if let Some(jobs) = way.files().and_then(|files| files.jobs()) {
        jobs.unstage_leases(leases);
    }
}

/// A lease's status sent to the record: true when it took it. A refusal is
/// logged with the lease's ids and status alone, never its material.
async fn status_sent(way: &WayIn, binding: &LeaseBinding, status: SecretLeaseStatus) -> bool {
    match send_status(way, lease_status_of(binding, status)).await {
        Ok(_) => true,
        Err(err) => {
            eprintln!("pill-hub: a lease's status was not recorded (ask {}, part {}, lease {}, status {}): {err}", binding.ask, binding.part, binding.lease_id, status.as_str());
            false
        }
    }
}

fn lease_status_of(binding: &LeaseBinding, status: SecretLeaseStatus) -> AskSecretLeaseStatus {
    AskSecretLeaseStatus {
        ask: binding.ask.clone(),
        part: binding.part.clone(),
        vault_state: None,
        vault_unlocked_until: None,
        lease_id: Some(binding.lease_id.clone()),
        lease_expires_at: None,
        lease_status: Some(status),
        verified_via: None,
    }
}

/// The minute's sweep: every lease past its time is ended, in the registry
/// and on its part, whether the registry held it or not (read from the
/// record), and what the registry holds is pruned. How many were ended.
pub async fn sweep_expired(way: &WayIn) -> usize {
    let now = way.clock.now();
    let mut ended: BTreeSet<String> = BTreeSet::new();
    for binding in way.secret_leases.expire(now) {
        unstage(way, [binding.lease_id.as_str()]);
        if status_sent(way, &binding, SecretLeaseStatus::Expired).await {
            ended.insert(binding.lease_id);
        }
    }
    let active = way.record.read(|store| store.secret_lease_asks(None, true)).await.unwrap_or_default();
    for ask in active {
        for part in &ask.parts {
            let lapsed = matches!(&part.spec, PartSpec::SecretLease { lease_status: Some(SecretLeaseStatus::Active), lease_expires_at: Some(at), .. } if *at <= now);
            let Some(binding) = binding_of(&ask, part).filter(|b| lapsed && !ended.contains(&b.lease_id)) else { continue };
            settle(way, binding.clone(), SecretLeaseStatus::Expired);
            if status_sent(way, &binding, SecretLeaseStatus::Expired).await {
                ended.insert(binding.lease_id);
            }
        }
    }
    ended.len()
}

pub(crate) async fn send_status(way: &WayIn, status: AskSecretLeaseStatus) -> Result<Applied, Rejected> {
    let id = {
        let mut ids = way.ids.lock().unwrap_or_else(PoisonError::into_inner);
        ids.ulid(way.clock.now()).to_string()
    };
    way.record.hub(format!("secret-lease:{id}"), Command::HubAskSecretLeaseStatus(status)).await
}

// ------------------------------------------------- the owner's commands

/// A lease part as the record keeps it, for the owner's commands.
struct LeasePart {
    ask: Ask,
    part: String,
    vault: VaultScope,
    lease_id: Option<String>,
    lease_status: Option<SecretLeaseStatus>,
    vault_state: Option<VaultLockState>,
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(Rejected::invalid(format!("{INVALID_ARG}: `{key}` is text"))),
    }
}

async fn lease_part(way: &WayIn, args: &Value) -> Result<Option<LeasePart>, Rejected> {
    let (Some(ask), Some(part)) = (text_arg(args, "ask")?, text_arg(args, "part")?) else {
        if args.get("ask").is_some_and(|v| !v.is_null()) || args.get("part").is_some_and(|v| !v.is_null()) {
            return Err(Rejected::invalid("name the `ask` and its `part` together"));
        }
        return Ok(None);
    };
    let ask: AskId = ask.parse().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `ask` is not an ask's id")))?;
    let row = ask_row(way, &ask).await.ok_or_else(|| Rejected::not_found(RowRef::new(RowKind::Ask, ask.to_string())))?;
    let found = row.parts.iter().find(|p| p.id == part).and_then(|p| match &p.spec {
        PartSpec::SecretLease { vault_integration, vault_profile_id, lease_id, lease_status, vault_state, .. } => {
            Some((VaultScope::of(vault_integration, vault_profile_id.as_ref()), lease_id.clone(), *lease_status, *vault_state))
        }
        _ => None,
    });
    let (vault, lease_id, lease_status, vault_state) = found.ok_or_else(|| Rejected::invalid(format!("{} has no secret lease part `{part}`", row.id)))?;
    Ok(Some(LeasePart { ask: row, part: part.to_owned(), vault, lease_id, lease_status, vault_state }))
}

/// The asks with lease parts of one vault integration, as the record keeps
/// them (any state).
pub(crate) async fn vault_asks(way: &WayIn, integration: &str) -> Result<Vec<Ask>, Rejected> {
    let integration = integration.to_owned();
    way.record.read(move |store| store.secret_lease_asks(Some(&integration), false)).await.map_err(|err| Rejected::Failed { error: err.to_string() })
}

fn vault_output(ask: Option<&AskId>, part: Option<&str>, vault_state: VaultLockState, until: Option<Millis>, lease_id: Option<String>, lease_status: Option<SecretLeaseStatus>, revoked: u32) -> Output {
    Output::SecretLeaseVaultState { ask: ask.map(ToString::to_string), part: part.map(str::to_owned), vault_state, vault_unlocked_until: until, lease_id, lease_status, revoked }
}

fn applied(way: &WayIn, output: Output) -> Applied {
    Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false }
}

/// The turn to show a vault's parts unlocked or locked, held until dropped:
/// each reads the record, then writes many parts, so one at a time. One turn
/// for the whole integration, as a lock of one profile reaches the leases
/// that name none ([`VaultScope::covers`]). None for a vault opened per
/// lease (NI-W4): its unlock waits on its machine, which never holds up a
/// lock, and shows its one part locked again itself when it finds the vault
/// locked meanwhile ([`SecretLeaseRegistry::generation`]).
async fn showing_turn(way: &WayIn, vault: &VaultScope) -> Option<tokio::sync::OwnedMutexGuard<()>> {
    if crate::integrations::vault_lease::is_lease_vault(vault) {
        return None;
    }
    let whole = VaultScope { integration: vault.integration.clone(), profile: None };
    Some(way.secret_leases.turn(&whole).lock_owned().await)
}

/// `integration.secret_lease_unlock` (`{ask, part, ttl_secs?, verified_via?}`):
/// the vault a lease part draws on, unlocked for a while, after the
/// member's own check on his device: shown unlocked on that part and on
/// every other lease part of the very same vault that waits for one
/// ([`takes_unlock`]). One opened per lease (Bitwarden, OpenBao, NI-W4) is
/// unlocked for that part alone. Never run beside another unlock or lock
/// that shows the vault's parts ([`showing_turn`]). Refused, it opens
/// nothing; another part it could not show unlocked stays locked. The
/// owner's alone.
async fn unlock(way: &WayIn, args: &Value) -> Result<Applied, Rejected> {
    let unnamed = || Rejected::invalid("name the `ask` and its `part`");
    let named = lease_part(way, args).await?.ok_or_else(unnamed)?;
    let _turn = showing_turn(way, &named.vault).await;
    // Read again: it may have been answered or withdrawn in the wait.
    let found = lease_part(way, args).await?.ok_or_else(unnamed)?;
    if !found.ask.part(&found.part).is_some_and(|part| takes_unlock(&found.ask, part)) {
        return Err(Rejected::invalid("that part is answered or not asked now, or its ask was withdrawn: nothing to unlock for"));
    }
    let verified_via = text_arg(args, "verified_via")?.map(str::to_owned);
    if verified_via.as_deref().is_some_and(|via| !VERIFIED_VIA.contains(&via)) {
        return Err(Rejected::invalid(format!("{INVALID_ARG}: `verified_via` is one of {}", VERIFIED_VIA.join(", "))));
    }
    let secs = match args.get("ttl_secs") {
        None | Some(Value::Null) => UNLOCK_DEFAULT_SECS,
        Some(value) => value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (UNLOCK_LEAST_SECS..=UNLOCK_MOST_SECS).contains(n))
            .ok_or_else(|| Rejected::invalid(format!("{INVALID_ARG}: `ttl_secs` is {UNLOCK_LEAST_SECS} to {UNLOCK_MOST_SECS}")))?,
    };
    // A vault opened per lease (NI-W4): the member's credential sent once
    // to the machine that keeps it, which opens it in its memory alone, for
    // this one part: its session reads one item, so no other part of the
    // same vault is ever shown unlocked by it.
    if crate::integrations::vault_lease::is_lease_vault(&found.vault) {
        let credential = crate::integrations::vault_lease::credential_arg(args).map_err(|why| Rejected::invalid(format!("{INVALID_ARG}: {why}")))?.ok_or_else(|| Rejected::invalid("give the vault's `credential`: its master password or token"))?;
        let until = crate::integrations::vault_lease::unlock(way, &found.ask.id, &found.part, &found.vault, credential, secs, verified_via).await?;
        return Ok(applied(way, vault_output(Some(&found.ask.id), Some(&found.part), VaultLockState::Unlocked, Some(until), found.lease_id, found.lease_status, 0)));
    }
    let until = way.clock.now().saturating_add(i64::from(secs) * 1_000);
    let unlocked = |ask: &AskId, part: &str| AskSecretLeaseStatus {
        ask: ask.clone(),
        part: part.to_owned(),
        vault_state: Some(VaultLockState::Unlocked),
        vault_unlocked_until: Some(until),
        lease_id: None,
        lease_expires_at: None,
        lease_status: None,
        verified_via: verified_via.clone(),
    };
    // The record first: the vault is open here only once its part says so.
    send_status(way, unlocked(&found.ask.id, &found.part)).await?;
    way.secret_leases.unlock_vault(&found.vault, until);
    let others = vault_asks(way, &found.vault.integration).await.unwrap_or_else(|err| {
        eprintln!("pill-hub: a vault's other lease parts were not shown unlocked: {err}");
        Vec::new()
    });
    for ask in others {
        for part in &ask.parts {
            let same = matches!(&part.spec, PartSpec::SecretLease { vault_integration, vault_profile_id, .. } if VaultScope::of(vault_integration, vault_profile_id.as_ref()) == found.vault);
            if same && takes_unlock(&ask, part) && !(ask.id == found.ask.id && part.id == found.part) {
                if let Err(err) = send_status(way, unlocked(&ask.id, &part.id)).await {
                    eprintln!("pill-hub: a lease part was not shown unlocked: {err}");
                }
            }
        }
    }
    Ok(applied(way, vault_output(Some(&found.ask.id), Some(&found.part), VaultLockState::Unlocked, Some(until), found.lease_id, found.lease_status, 0)))
}

/// What the hub holds of a vault dropped ([`SecretLeaseRegistry::lock_vault`]):
/// each lease ended is added to `revoked` and held for no job any more.
fn drop_held(way: &WayIn, vault: &VaultScope, revoked: &mut BTreeSet<String>) {
    let ended = way.secret_leases.lock_vault(vault);
    unstage(way, ended.iter().map(|binding| binding.lease_id.as_str()));
    revoked.extend(ended.into_iter().map(|binding| binding.lease_id));
}

/// What the record still shows open of a vault being locked, as the status
/// that ends each: its active leases (ended in the registry here), and its
/// parts not shown locked that may still lend.
async fn left_to_lock(way: &WayIn, vault: &VaultScope) -> Result<Vec<AskSecretLeaseStatus>, Rejected> {
    let mut left = Vec::new();
    for ask in vault_asks(way, &vault.integration).await? {
        for part in &ask.parts {
            let PartSpec::SecretLease { vault_integration, vault_profile_id, vault_state, lease_id, lease_status, lease_expires_at, .. } = &part.spec else { continue };
            if !vault.covers(&VaultScope::of(vault_integration, vault_profile_id.as_ref())) {
                continue;
            }
            let active = *lease_status == Some(SecretLeaseStatus::Active);
            // One whose time ran out before the minute's sweep reached it
            // expired: never told as revoked by this lock.
            let lapsed = lease_expires_at.is_some_and(|at| at <= way.clock.now());
            let ended = if lapsed { SecretLeaseStatus::Expired } else { SecretLeaseStatus::Revoked };
            if active {
                if let Some(binding) = binding_of(&ask, part) {
                    settle(way, binding, ended);
                }
            }
            let open = ask.state != AskState::Withdrawn && !part.acted_yes() && *vault_state != Some(VaultLockState::Locked);
            if !active && !open {
                continue;
            }
            left.push(AskSecretLeaseStatus {
                ask: ask.id.clone(),
                part: part.id.clone(),
                vault_state: Some(VaultLockState::Locked),
                vault_unlocked_until: None,
                lease_id: lease_id.clone().filter(|_| active),
                lease_expires_at: None,
                lease_status: active.then_some(ended),
                verified_via: None,
            });
        }
    }
    Ok(left)
}

/// Every part of a vault shown locked and every lease of it ended in the
/// record, read again until nothing is left: a yes given as it is locked has
/// its lease ended too. What the record would not take, after
/// [`LOCK_PASSES`], is the error. `revoked` gains each lease it revoked and
/// loses each that had expired.
async fn show_vault_locked(way: &WayIn, vault: &VaultScope, revoked: &mut BTreeSet<String>) -> Result<(), Rejected> {
    let mut refused = None;
    for _ in 0..LOCK_PASSES {
        let left = left_to_lock(way, vault).await?;
        if left.is_empty() {
            return Ok(());
        }
        for status in left {
            let (lease, ended) = (status.lease_id.clone(), status.lease_status);
            match send_status(way, status).await {
                Ok(_) => {
                    if let Some(lease) = lease {
                        if ended == Some(SecretLeaseStatus::Expired) {
                            revoked.remove(&lease);
                        } else {
                            revoked.insert(lease);
                        }
                    }
                }
                Err(err) => refused = Some(err),
            }
        }
    }
    let left = left_to_lock(way, vault).await?.len();
    if left == 0 {
        return Ok(());
    }
    let refused = refused.unwrap_or_else(|| Rejected::conflict("the vault's leases kept changing as it was locked: lock it again"));
    eprintln!("pill-hub: {left} lease parts of a {} vault were not shown locked: {refused}", vault.integration);
    Err(refused)
}

/// `integration.secret_lease_lock` (`{ask?, part?, vault_profile_id?}`): a
/// vault locked now (one tap). Every lease it reaches ([`VaultScope::covers`])
/// is revoked, those the registry holds and every one the record holds
/// active (a restarted hub's too), and every lease part it reaches that
/// lent nothing yet ([`Part::acted_yes`]) is shown locked, on an answered
/// ask too, whether asked now or not and even if answered no: a part asked
/// later, or its no taken back, never lends from an unlock since taken
/// back. What the hub holds is dropped at once; it is done only once the
/// record shows nothing left to lock ([`show_vault_locked`]), and what
/// could not be written is the error returned, never a vault said locked
/// whose parts still lend. The owner's alone.
async fn lock(way: &WayIn, args: &Value) -> Result<Applied, Rejected> {
    let found = lease_part(way, args).await?;
    let vault = match (&found, text_arg(args, "vault_profile_id")?) {
        (Some(found), None) => found.vault.clone(),
        (Some(found), Some(profile)) if found.vault.profile.as_ref().is_some_and(|p| p.as_str() == profile) => found.vault.clone(),
        (Some(_), Some(_)) => return Err(Rejected::invalid("that part draws on another vault")),
        (None, Some(profile)) => {
            let profile: IntegrationProfileId = profile.parse().map_err(|_| Rejected::invalid(format!("{INVALID_ARG}: `vault_profile_id` is not a profile's id")))?;
            let id = profile.clone();
            let row = way
                .record
                .read(move |store| store.find::<IntegrationProfileRow>(id.as_str()))
                .await
                .map_err(|err| Rejected::Failed { error: err.to_string() })?
                .ok_or_else(|| Rejected::not_found(RowRef::new(RowKind::IntegrationProfile, profile.to_string())))?;
            VaultScope::of(&row.integration_id, Some(&profile))
        }
        (None, None) => return Err(Rejected::invalid("name the `ask` and `part`, or the `vault_profile_id`")),
    };
    // At once, not after an unlock under way; then again in its turn, with
    // what that unlock opened.
    let mut revoked = BTreeSet::new();
    drop_held(way, &vault, &mut revoked);
    let _turn = showing_turn(way, &vault).await;
    drop_held(way, &vault, &mut revoked);
    let shown = show_vault_locked(way, &vault, &mut revoked).await;
    // Locked on its machine too (NI-W4): best effort, as it locks itself at
    // its own deadline; after the record, which a slow machine never holds
    // up, and whether the record took it or not.
    if crate::integrations::vault_lease::is_lease_vault(&vault) {
        crate::integrations::vault_lease::lock_best_effort(way, &vault).await;
    }
    shown?;
    let (ask, part) = match &found {
        Some(found) => (Some(&found.ask.id), Some(found.part.as_str())),
        None => (None, None),
    };
    let count = u32::try_from(revoked.len()).unwrap_or(u32::MAX);
    Ok(applied(way, vault_output(ask, part, VaultLockState::Locked, None, None, None, count)))
}

/// `integration.secret_lease_revoke` (`{ask, part, lease_id}`): one lease
/// ended now, its material dropped. The owner's alone.
async fn revoke(way: &WayIn, args: &Value) -> Result<Applied, Rejected> {
    let found = lease_part(way, args).await?.ok_or_else(|| Rejected::invalid("name the `ask` and its `part`"))?;
    let lease_id = text_arg(args, "lease_id")?.ok_or_else(|| Rejected::invalid("name the `lease_id`"))?;
    if found.lease_id.as_deref() != Some(lease_id) {
        return Err(Rejected::invalid("that part lends no such lease"));
    }
    let state_now = |way: &WayIn| {
        let until = way.secret_leases.vault_unlocked_until(&found.vault, way.clock.now());
        (if until.is_some() { VaultLockState::Unlocked } else { found.vault_state.unwrap_or(VaultLockState::Locked) }, until)
    };
    if found.lease_status.is_some_and(SecretLeaseStatus::is_settled) {
        let (state, until) = state_now(way);
        return Ok(applied(way, vault_output(Some(&found.ask.id), Some(&found.part), state, until, found.lease_id, found.lease_status, 0)));
    }
    match found.ask.part(&found.part).and_then(|part| binding_of(&found.ask, part)) {
        Some(binding) => settle(way, binding, SecretLeaseStatus::Revoked),
        None => {
            unstage(way, [lease_id]);
            way.secret_leases.revoke(lease_id);
        }
    }
    send_status(
        way,
        AskSecretLeaseStatus { ask: found.ask.id.clone(), part: found.part.clone(), vault_state: None, vault_unlocked_until: None, lease_id: Some(lease_id.to_owned()), lease_expires_at: None, lease_status: Some(SecretLeaseStatus::Revoked), verified_via: None },
    )
    .await?;
    let (state, until) = state_now(way);
    Ok(applied(way, vault_output(Some(&found.ask.id), Some(&found.part), state, until, Some(lease_id.to_owned()), Some(SecretLeaseStatus::Revoked), 1)))
}

/// One of the lease commands, the owner's alone, or none for another name.
pub async fn command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<Applied, Rejected>> {
    if ![SECRET_LEASE_UNLOCK_COMMAND, SECRET_LEASE_LOCK_COMMAND, SECRET_LEASE_REVOKE_COMMAND].contains(&name) {
        return None;
    }
    if let Err(refused) = crate::integrations::owner_only(way, actor, name).await {
        return Some(Err(refused));
    }
    Some(match name {
        SECRET_LEASE_UNLOCK_COMMAND => unlock(way, args).await,
        SECRET_LEASE_LOCK_COMMAND => lock(way, args).await,
        _ => revoke(way, args).await,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(lease: &str, thread: &ThreadId, expires_at: Millis) -> LeaseBinding {
        LeaseBinding {
            lease_id: lease.into(),
            ask: AskId::parse("ask_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
            part: "p1".into(),
            thread: thread.clone(),
            vault: VaultScope::of("Bitwarden", None),
            item_name: "Cloudflare API token".into(),
            item_ref: None,
            target_host: "api.cloudflare.com".into(),
            env: None,
            expires_at,
        }
    }

    #[test]
    fn sealed_material_never_prints() {
        let sealed = Sealed::new(b"hunter2-very-secret".to_vec());
        assert_eq!(format!("{sealed:?}"), "[REDACTED]");
        assert_eq!(format!("{:?}", Some(&sealed)), "Some([REDACTED])");
        let registry = SecretLeaseRegistry::default();
        assert!(!format!("{registry:?}").contains("hunter2"));
    }

    #[test]
    fn a_lease_goes_once_to_its_own_thread_and_host_while_it_lasts() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let other = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAW").unwrap();
        let registry = SecretLeaseRegistry::default();
        let lease = "slse_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        registry.admit(binding(lease, &thread, 10_000), 1_000).unwrap();
        assert_eq!(registry.admit(binding(lease, &thread, 10_000), 1_000), Ok(()));
        assert_eq!(registry.admit(binding(lease, &other, 10_000), 1_000), Err(LeaseRefusal::Rebound));
        registry.seal(lease, Sealed::new(b"s3cr3t".to_vec()), 2_000).unwrap();
        assert_eq!(registry.take_sealed_for_run(lease, &other, "api.cloudflare.com", 2_000).unwrap_err(), LeaseRefusal::WrongThread);
        assert_eq!(registry.take_sealed_for_run(lease, &thread, "evil.example", 2_000).unwrap_err(), LeaseRefusal::WrongHost);
        let taken = registry.take_sealed_for_run(lease, &thread, "API.cloudflare.com", 2_000).unwrap().expect("sealed");
        assert_eq!(taken.expose(), b"s3cr3t");
        drop(taken);
        assert_eq!(registry.take_sealed_for_run(lease, &thread, "api.cloudflare.com", 2_000).unwrap_err(), LeaseRefusal::Used);
        assert_eq!(registry.status(lease), Some(SecretLeaseStatus::Used));
        // Its tombstone: never admitted again.
        assert_eq!(registry.admit(binding(lease, &thread, 10_000), 2_000), Err(LeaseRefusal::Used));
    }

    /// A lease for an IPv6 host goes to a run that names the same address
    /// in any form, its port the same; never to another, or to no host.
    #[test]
    fn a_lease_for_an_ipv6_host_goes_to_the_same_address_however_written() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let registry = SecretLeaseRegistry::default();
        let lease = "slse_01ARZ3NDEKTSV4RRFFQ69G5FA6";
        let bound = LeaseBinding { target_host: target_host_checked("[0:0:0:0:0:ffff:7f00:1]:8200").unwrap(), ..binding(lease, &thread, 10_000) };
        registry.admit(bound, 1_000).unwrap();
        for wrong in ["[::1]:8200", "[::ffff:127.0.0.1]", "[::ffff:127.0.0.1]:8201", "127.0.0.1:8200", "[::ffff:127.0.0.1", ""] {
            assert_eq!(registry.take_sealed_for_run(lease, &thread, wrong, 2_000).unwrap_err(), LeaseRefusal::WrongHost, "{wrong}");
        }
        assert!(registry.take_sealed_for_run(lease, &thread, "[0:0:0:0:0:FFFF:7F00:1]:8200", 2_000).is_ok());
    }

    /// An ask whose `p1` lent a lease for `host`, as a record kept it.
    fn lent_ask(lease: &str, thread: Option<&ThreadId>, host: &str) -> Ask {
        serde_json::from_value(serde_json::json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "thread": thread, "title": "Lend a token", "state": "answered",
            "raised": { "by": { "kind": "hub" }, "at": 1_000 }, "rev": 1, "created_rev": 1,
            "parts": [{
                "id": "p1",
                "spec": {
                    "kind": "secret_lease", "vault_integration": "Bitwarden", "item_name": "API token", "target_host": host, "ttl_secs": 900, "why": "Deploy",
                    "vault_state": "unlocked", "lease_id": lease, "lease_expires_at": 10_000, "lease_status": "active"
                }
            }]
        }))
        .unwrap()
    }

    /// A lease is live only on the member's own yes: never on one a Hive or
    /// the owner's assistant gave for him, one that names nobody or that
    /// lapsed, nor once its ask is withdrawn or its time is out.
    #[test]
    fn a_lease_is_live_only_on_the_members_own_yes() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let answered = |change: serde_json::Value| {
            let mut ask = lent_ask("slse_01ARZ3NDEKTSV4RRFFQ69G5FA9", Some(&thread), "api.cloudflare.com");
            let mut answer = serde_json::json!({ "value": { "kind": "yes" }, "by": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "at": 1_000, "through": "web" });
            answer.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            ask.parts[0].answer = Some(serde_json::from_value(answer).unwrap());
            ask
        };
        let own = answered(serde_json::json!({}));
        assert!(live_in_record(&own, &own.parts[0], 2_000));
        assert_eq!(bindings_of(&own, 2_000).len(), 1);
        assert!(bindings_of(&own, 10_000).is_empty(), "its time is out");
        for change in [
            serde_json::json!({ "by": null }),
            serde_json::json!({ "through": pill_proto::ask::ASSISTANT_THROUGH }),
            serde_json::json!({ "hive": thread }),
            serde_json::json!({ "lapsed": "it changed since" }),
            serde_json::json!({ "value": { "kind": "no" } }),
        ] {
            let ask = answered(change.clone());
            assert!(!live_in_record(&ask, &ask.parts[0], 2_000), "{change}");
            assert!(bindings_of(&ask, 2_000).is_empty(), "{change}");
        }
        let withdrawn = Ask { state: AskState::Withdrawn, ..own };
        assert!(bindings_of(&withdrawn, 2_000).is_empty(), "withdrawn");
    }

    /// A lease whose host the record kept before hosts were made canonical
    /// (an IPv6 address in full, capitals, a port with zeros) is bound to
    /// the one form a run's host is read in, so it still goes to that host.
    #[test]
    fn a_lease_kept_with_a_host_in_an_older_form_is_bound_to_its_canonical_one() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let lease = "slse_01ARZ3NDEKTSV4RRFFQ69G5FA7";
        for (kept, canonical) in [
            ("[0:0:0:0:0:FFFF:7F00:1]:8200", "[::ffff:127.0.0.1]:8200"),
            ("[2001:0DB8:0000:0000:0000:0000:0000:0001]", "[2001:db8::1]"),
            (" API.Cloudflare.com ", "api.cloudflare.com"),
            ("[::1]:0443", "[::1]:443"),
        ] {
            let ask = lent_ask(lease, Some(&thread), kept);
            let bound = binding_of(&ask, &ask.parts[0]).expect("a binding");
            assert_eq!(bound.target_host, canonical, "{kept}");
            assert_eq!((bound.lease_id.as_str(), &bound.thread, bound.part.as_str(), bound.expires_at), (lease, &thread, "p1", 10_000));
            assert_eq!(bound.vault, VaultScope::of("bitwarden", None));
            for asked in [kept, canonical] {
                let registry = SecretLeaseRegistry::default();
                registry.admit(bound.clone(), 1_000).unwrap();
                assert!(registry.take_sealed_for_run(lease, &thread, asked, 2_000).is_ok(), "{kept} asked as {asked}");
            }
        }
    }

    /// A host the record kept that is none now (a wildcard, a number a
    /// resolver reads as an address) still binds, so its lease can be
    /// revoked or expire, but goes to no run: not even one naming it alike.
    #[test]
    fn a_lease_kept_with_a_host_no_longer_valid_goes_to_no_run() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let lease = "slse_01ARZ3NDEKTSV4RRFFQ69G5FA8";
        for kept in ["0.0.0.0:8200", "[::]", "2130706433", "127.1", "*.Example.com", "[::1", ""] {
            let ask = lent_ask(lease, Some(&thread), kept);
            let bound = binding_of(&ask, &ask.parts[0]).expect("a binding");
            assert_eq!(bound.target_host, kept.to_ascii_lowercase(), "{kept}");
            let registry = SecretLeaseRegistry::default();
            registry.admit(bound, 1_000).unwrap();
            for asked in [kept, "127.0.0.1", "[::1]", "a.example.com"] {
                assert_eq!(registry.take_sealed_for_run(lease, &thread, asked, 2_000).unwrap_err(), LeaseRefusal::WrongHost, "{kept} asked as {asked}");
            }
            assert!(registry.revoke(lease).is_some(), "{kept}: still revoked");
        }
        // No thread to lend it to: no binding.
        let ask = lent_ask(lease, None, "api.cloudflare.com");
        assert!(binding_of(&ask, &ask.parts[0]).is_none());
    }

    #[test]
    fn expiry_revoke_and_lock_drop_the_material_and_prune() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let registry = SecretLeaseRegistry::default();
        let (a, b, c) = ("slse_01ARZ3NDEKTSV4RRFFQ69G5FA1", "slse_01ARZ3NDEKTSV4RRFFQ69G5FA2", "slse_01ARZ3NDEKTSV4RRFFQ69G5FA3");
        for lease in [a, b, c] {
            registry.admit(binding(lease, &thread, 10_000), 1_000).unwrap();
            registry.seal(lease, Sealed::new(b"x".to_vec()), 1_000).unwrap();
        }
        assert!(registry.revoke(a).is_some() && !registry.is_sealed(a));
        assert!(registry.revoke(a).is_none(), "once");
        assert_eq!(registry.admit(binding(a, &thread, 10_000), 2_000), Err(LeaseRefusal::Revoked), "a tombstone");
        assert_eq!(registry.take_sealed_for_run(a, &thread, "api.cloudflare.com", 2_000).unwrap_err(), LeaseRefusal::Revoked);
        let vault = VaultScope::of("bitwarden", None);
        registry.unlock_vault(&vault, 5_000);
        assert_eq!(registry.vault_unlocked_until(&vault, 2_000), Some(5_000));
        // A profile's lock reaches the integration's leases with no profile.
        let profile: IntegrationProfileId = "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        let revoked = registry.lock_vault(&VaultScope::of("BITWARDEN", Some(&profile)));
        assert_eq!(revoked.len(), 2);
        assert!(!registry.is_sealed(b) && !registry.is_sealed(c));
        assert_eq!(registry.vault_unlocked_until(&vault, 2_000), None);
        assert!(!VaultScope::of("bitwarden", Some(&profile)).covers(&VaultScope::of("openbao", None)));
        let d = "slse_01ARZ3NDEKTSV4RRFFQ69G5FA4";
        registry.admit(binding(d, &thread, 10_000), 1_000).unwrap();
        registry.seal(d, Sealed::new(b"x".to_vec()), 1_000).unwrap();
        assert_eq!(registry.take_sealed_for_run(d, &thread, "api.cloudflare.com", 10_000).unwrap_err(), LeaseRefusal::Expired);
        assert!(!registry.is_sealed(d));
        assert_eq!(registry.seal(d, Sealed::new(b"x".to_vec()), 10_001), Err(LeaseRefusal::Expired));
        // Past their time, settled leases are pruned.
        assert_eq!(registry.len(), 4);
        registry.expire(10_001);
        assert!(registry.is_empty());
        // One withdrawn with its ask is revoked at once.
        let e = "slse_01ARZ3NDEKTSV4RRFFQ69G5FA5";
        registry.admit(binding(e, &thread, 20_000), 11_000).unwrap();
        assert_eq!(registry.revoke_ask(&binding(e, &thread, 0).ask).len(), 1);
        assert_eq!(registry.status(e), Some(SecretLeaseStatus::Revoked));
    }
}
