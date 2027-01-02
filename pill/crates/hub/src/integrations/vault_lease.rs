//! Bitwarden & OpenBao single-item secret leases (NI-W4): the hub's side of
//! a vault opened for one approved lease alone.
//!
//! The member unlocks a vault from one lease part in Inbox, typing its
//! master password (Bitwarden) or a token (OpenBao): the credential goes
//! once, over the node's own line, to the machine that keeps the vault's
//! profile ([`IntegrationOp::VaultUnlock`]), which keeps the vault's session
//! in its memory alone for at most [`VAULT_SESSION_MOST_SECS`]. Nothing of
//! it is kept here. Once the member says yes, the hub asks that machine for
//! the one item ([`IntegrationOp::VaultFetchItem`]); the machine locks the
//! vault again the moment it is read, whether the read worked or not, and
//! the hub seals the value in [`crate::secret_leases::SecretLeaseRegistry`]
//! until its run takes it, once. An unlock is one part's alone, as the
//! machine's session reads one item: no other part of the vault is ever
//! shown unlocked by it, and it is shown locked again at once. There is no
//! long-lived unlock, and no vault pill in a thread's chrome
//! (`dec_01MABF7QFWH76ANC4TTM7CNTP8`).
//!
//! Each vault's unlocks, reads and locks take turns
//! ([`crate::secret_leases::SecretLeaseRegistry::turn`]), and each unlock
//! has a generation: one locked, or opened again, while its machine was
//! still opening it is locked there again ([`LockAgain`]), never shown open.
//!
//! A run is given a leased value in its environment alone: an
//! `integration_exec` call's `secret_lease` ([`lease_for_exec`]) or a
//! `job_start`'s `secret_leases` ([`stage_job_leases`]), each checked against
//! the lease's binding (its thread, its host, its integration) and the
//! machine's feature before the one-shot lease is taken. Nothing here
//! prints, logs or keeps a credential or a value.

use std::sync::Arc;
use std::time::Duration;

use pill_proto::integrations_exec::{env_name_ok, ephemeral_env_reserved, host_matches_allowlist, lease_env_never_taken, read_only_unlisted, same_vault_server, vault_server_check, IntegrationOp, IntegrationResult, IntegrationRunSpec, SecretString, VaultKind, VAULT_SESSION_MOST_SECS};
use pill_proto::*;
use serde_json::Value;

use super::{catalog, plan_owner_step_for, Entry, IntegrationManifest, OwnerStep, Planned, ANSWER_GRACE};
use crate::jobs::{check_feature_or_away, FeatureGate};
use crate::secret_leases::{self, LeaseBinding, LeaseRefusal, Sealed, VaultScope};
use crate::way_in::WayIn;

/// How long a run that takes a lease waits for its item, still being read
/// from the vault, before it is refused.
pub const FETCH_WAIT: Duration = Duration::from_secs(20);

/// How long the hub waits for a vault's machine to open it (Bitwarden may
/// sign in first).
const VAULT_WAIT: Duration = Duration::from_secs(45);

/// How long the hub waits for a vault's machine to say it locked it.
const LOCK_WAIT: Duration = Duration::from_secs(15);

/// The shortest value a lease may lend, in bytes: a machine cannot hide a
/// shorter one from what a run prints, and refuses it.
const VALUE_LEAST: usize = 6;

/// The longest credential the member may type, in bytes.
pub const CREDENTIAL_MOST: usize = 4096;

/// The prefix of the name a `job_start`'s leased variable is recorded
/// under in its `secrets` (the variable to `lease:<lease_id>`): never a kept
/// secret's, so a job given one cannot be read again after a restart and
/// fails closed ([`crate::jobs`]'s `rotated_since`).
pub const JOB_LEASE_PREFIX: &str = pill_proto::ask::LEASE_SECRET_PREFIX;

/// Whether a job's secret name is a lease's ([`JOB_LEASE_PREFIX`]).
pub fn is_job_lease(name: &str) -> bool {
    name.starts_with(JOB_LEASE_PREFIX)
}

/// Where a vault is kept: its kind, its catalog entry, its profile (if it
/// has one) and the machine that keeps it.
struct VaultHost {
    kind: VaultKind,
    entry: Entry,
    profile: Option<IntegrationProfileRow>,
    node: NodeId,
    /// What its orders are planned for.
    planned: Planned,
}

impl VaultHost {
    /// The vault by the very profile it is kept under, however a lease
    /// names it: what its turn goes by.
    fn scope(&self) -> VaultScope {
        VaultScope::of(self.kind.integration_id(), self.profile.as_ref().map(|p| &p.id))
    }

    fn lock_op(&self) -> Result<IntegrationOp, String> {
        Ok(IntegrationOp::VaultLock { run: vault_run(self)?, vault_kind: self.kind })
    }
}

/// The vault a lease part draws on, and the machine that keeps it: its
/// profile named, else the integration's one profile. Refused plainly when
/// it is not a vault this lease unlocks, not connected, or kept nowhere.
async fn vault_host(way: &WayIn, vault: &VaultScope) -> Result<VaultHost, String> {
    let kind = VaultKind::of_integration(&vault.integration).ok_or_else(|| format!("{} is not a vault a lease unlocks", vault.integration))?;
    let entry = catalog().get(kind.integration_id()).cloned().ok_or_else(|| format!("{} is not in the catalog", kind.integration_id()))?;
    let integration = kind.integration_id().to_owned();
    let named = vault.profile.clone();
    let (profile, connection, revoked) = way
        .record
        .read(move |store| {
            let connection = store.integration_connection_of(&integration)?;
            let profiles = store.integration_profiles_of(&integration)?;
            let revoked: std::collections::HashSet<NodeId> = store.all::<pill_proto::Node>()?.into_iter().filter(|n| n.revoked).map(|n| n.id).collect();
            Ok::<_, pill_record::StoreError>((connection, profiles, revoked))
        })
        .await
        .map_err(|err| err.to_string())
        .and_then(|(connection, profiles, revoked)| {
            let Some(connection) = connection else { return Err(format!("{} is not connected: connect it in Settings, Integrations", entry.name())) };
            let profile = match &named {
                Some(id) => Some(profiles.into_iter().find(|p| &p.id == id).ok_or_else(|| format!("{} has no such profile", entry.name()))?),
                None => match profiles.len() {
                    0 => None,
                    1 => profiles.into_iter().next(),
                    _ => return Err(format!("{} has more than one profile: the lease names none", entry.name())),
                },
            };
            Ok((profile, connection, revoked))
        })?;
    let node = profile.as_ref().and_then(|p| p.node_id.clone()).or_else(|| connection.default_node_id.clone()).ok_or_else(|| format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name()))?;
    // Never a machine unpaired since: it is sent no credential.
    if revoked.contains(&node) {
        return Err(format!("the machine that keeps {} is no longer paired: the owner picks another in Settings, Integrations", entry.name()));
    }
    let planned = Planned::of(profile.as_ref(), Some(&connection));
    Ok(VaultHost { kind, entry, profile, node, planned })
}

/// The vault as it is kept now that its turn is held, `host` being how it
/// was as that turn was waited for: a profile removed, moved to another
/// machine or replaced meanwhile, or with none its connection, is refused, so
/// it is never sent a credential or read.
async fn host_still(way: &WayIn, vault: &VaultScope, host: &VaultHost) -> Result<VaultHost, String> {
    let now = vault_host(way, vault).await?;
    if now.scope() != host.scope() || now.node != host.node || now.planned != host.planned {
        return Err(moved_meanwhile(host.entry.name(), host.profile.is_some()));
    }
    Ok(now)
}

/// What a vault is refused with once it is kept otherwise than as its turn was
/// waited for: a profile is named only where it had one.
fn moved_meanwhile(name: &str, had_profile: bool) -> String {
    if had_profile {
        format!("{name}'s profile was removed or moved while its vault waited its turn: try again")
    } else {
        format!("{name} was disconnected, moved or given a profile while its vault waited its turn: try again")
    }
}

/// What the vault's machine runs, as the host's own step on the profile
/// (its folders, its variables): the node builds the words itself.
fn vault_run(host: &VaultHost) -> Result<IntegrationRunSpec, String> {
    let mut run = plan_owner_step_for(&host.entry, host.profile.as_ref(), OwnerStep::Probe)?;
    run.argv.clear();
    run.proxied = false;
    Ok(run)
}

/// The machine, checked to be there and new enough: an older one is never
/// sent a credential or asked for a value.
fn files_for(way: &WayIn, host: &VaultHost) -> Result<Arc<crate::files::Files>, String> {
    let files = way.files().ok_or("the hub is still starting: retry")?.clone();
    match check_feature_or_away(|| way.outbox.connected(&host.node), || files.opens_vault_leases(&host.node)) {
        FeatureGate::Supported => Ok(files),
        FeatureGate::Away => Err(format!("{} is away", files.name_of(&host.node))),
        FeatureGate::Unsupported => Err(format!("{} runs a pill.dev from before vault secret leases: update pill.dev on that machine, then retry", files.name_of(&host.node))),
    }
}

/// The member's credential, as `integration.secret_lease_unlock` gives it:
/// text, not blank, at most [`CREDENTIAL_MOST`] bytes. What is said of one
/// refused names its size alone.
pub fn credential_arg(args: &Value) -> Result<Option<SecretString>, String> {
    match args.get("credential") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Err("`credential` is empty".into()),
        Some(Value::String(text)) if text.len() > CREDENTIAL_MOST => Err(format!("`credential` is {} bytes: at most {CREDENTIAL_MOST}", text.len())),
        Some(Value::String(text)) => Ok(Some(SecretString::new(text.as_str()))),
        Some(_) => Err("`credential` is text".into()),
    }
}

/// Whether a Bitwarden server address may be set: the very check its
/// machine makes before it sets one ([`vault_server_check`]).
pub fn bitwarden_server_ok(server: &str) -> Result<(), String> {
    vault_server_check(server)
}

/// The Bitwarden server a profile names, if it names one.
fn server_of(row: Option<&IntegrationProfileRow>) -> Option<String> {
    row.and_then(|r| r.fields.get("server")).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Before a Bitwarden profile signs in: its server set first, in its own
/// folder, when it names one (`bw config server`, the owner's step, never
/// an agent's), so `bw login --apikey` and every unlock after reach it. One
/// set already is left alone: `bw` refuses to set one while it is signed in,
/// and a profile signing in again often is.
pub async fn bitwarden_server_first(way: &WayIn, actor: &Actor, entry: &Entry, row: Option<&IntegrationProfileRow>, node: &NodeId) -> Result<(), String> {
    if VaultKind::of_integration(&entry.id) != Some(VaultKind::Bitwarden) {
        return Ok(());
    }
    let (Some(planned), Some(server)) = (row.map(|row| Planned::Profile(row.id.clone())), server_of(row)) else { return Ok(()) };
    bitwarden_server_ok(&server)?;
    let step = |argv: Vec<String>| -> Result<IntegrationRunSpec, String> {
        let mut run = plan_owner_step_for(entry, row, OwnerStep::Login)?;
        run.argv = argv;
        Ok(run)
    };
    if let Ok(IntegrationResult::Ran(out)) = super::owner_step(way, actor, node, &planned, step(vec!["status".into()])?, OwnerStep::Login, None).await {
        let set = serde_json::from_str::<Value>(out.stdout.trim()).ok().and_then(|said| said.get("serverUrl").and_then(Value::as_str).map(str::to_owned));
        if out.exit_code == Some(0) && set.is_some_and(|set| same_vault_server(&set, &server)) {
            return Ok(());
        }
    }
    match super::owner_step(way, actor, node, &planned, step(vec!["config".into(), "server".into(), server])?, OwnerStep::Login, None).await? {
        IntegrationResult::Ran(out) if out.exit_code == Some(0) => Ok(()),
        IntegrationResult::Ran(_) => Err("Bitwarden did not take that server address: sign this profile out, then sign in again".into()),
        IntegrationResult::Refused { reason } => Err(reason),
        _ => Err("the vault's machine answered something else".into()),
    }
}

/// OpenBao's one-time token at sign-in (`integration.owner_step` `probe`'s
/// `verify_token`): checked on the profile's machine (`bao token lookup`, as
/// an unlock does) and dropped there at once (locked again), never kept on
/// the machine, the hub or the record. It has that machine's one session for
/// the profile while it is checked, so it waits for its turn, and a lease's
/// unlock open on it is forgotten and shown locked first, never left shown
/// open with nothing behind it.
pub async fn verify_token(way: &WayIn, entry: &Entry, row: Option<&IntegrationProfileRow>, planned: &Planned, node: &NodeId, token: SecretString) -> Result<(), String> {
    if VaultKind::of_integration(&entry.id) != Some(VaultKind::OpenBao) {
        return Err(format!("{} takes no token to check its sign-in with", entry.name()));
    }
    let mut host = VaultHost { kind: VaultKind::OpenBao, entry: entry.clone(), profile: row.cloned(), node: node.clone(), planned: planned.clone() };
    let files = files_for(way, &host)?;
    let vault = host.scope();
    let turn = turn_to_open(way, &vault, &vault).await;
    // Dropped at once, whatever the check said.
    let _again = LockAgain::of(&files, &host, turn)?;
    if host.profile.is_some() {
        host = host_still(way, &vault, &host).await?;
    }
    let run = vault_run(&host)?;
    way.secret_leases.begin_unlock(&vault);
    let op = IntegrationOp::VaultUnlock { run, vault_kind: VaultKind::OpenBao, credential: token, ttl_secs: 1, server: None };
    match files.integration_planned(node, &host.planned, op, VAULT_WAIT + ANSWER_GRACE).await? {
        IntegrationResult::VaultUnlocked { .. } => Ok(()),
        IntegrationResult::Refused { reason } => Err(reason),
        _ => Err("the vault's machine answered something else".into()),
    }
}

/// A vault's turn to be opened anew, which ends the session its machine
/// holds: taken only once every lease the member approved on it already has
/// its item read. The record says which those are, never what this registry
/// heard of yet: a yes is heard a moment after it is kept. Every part still
/// without a lease is shown locked first, so no yes comes between that look
/// and the new unlock. `kept` is the vault by its own profile
/// ([`VaultHost::scope`]).
async fn turn_to_open(way: &WayIn, vault: &VaultScope, kept: &VaultScope) -> Turn {
    // Twice at most in practice: once every part is shown locked, no other
    // lease of the vault can be approved. Bounded all the same.
    for _ in 0..3 {
        let turn = way.secret_leases.turn(kept).lock_owned().await;
        show_locked(way, vault).await;
        let unread = approved_unread(way, vault).await;
        let reading = way.secret_leases.vault_fetch(vault);
        if unread.is_empty() && reading.is_none() {
            return turn;
        }
        // Read now, in the turn let go for it.
        drop(turn);
        for binding in unread {
            ready(way, &binding.ask, &binding.lease_id).await;
        }
        if let Some(mut reading) = reading {
            let _ = tokio::time::timeout(FETCH_WAIT, reading.wait_for(|done| *done)).await;
        }
    }
    way.secret_leases.turn(kept).lock_owned().await
}

/// The leases of a vault the record holds approved and live whose item is
/// not read yet, heard of here or not.
async fn approved_unread(way: &WayIn, vault: &VaultScope) -> Vec<LeaseBinding> {
    let now = way.clock.now();
    let asks = secret_leases::vault_asks(way, &vault.integration).await.unwrap_or_default();
    asks.iter()
        .flat_map(|ask| secret_leases::bindings_of(ask, now))
        .filter(|binding| vault.covers(&binding.vault) && !way.secret_leases.is_sealed(&binding.lease_id) && !way.secret_leases.status(&binding.lease_id).is_some_and(SecretLeaseStatus::is_settled))
        .collect()
}

type Turn = tokio::sync::OwnedMutexGuard<()>;

/// A vault whose machine may still hold it open: dropped, that machine is
/// told to lock it (best effort: it locks itself at its own deadline), apart
/// from whoever dropped it and with the vault's turn held until it answered,
/// so the next unlock is never the one it locks. However an unlock or a read
/// ends (refused, timed out, called off), nothing stays open unseen.
struct LockAgain {
    files: Arc<crate::files::Files>,
    node: NodeId,
    integration: String,
    planned: Planned,
    op: Option<IntegrationOp>,
    turn: Option<Turn>,
}

impl LockAgain {
    fn of(files: &Arc<crate::files::Files>, host: &VaultHost, turn: Turn) -> Result<LockAgain, String> {
        Ok(LockAgain { files: files.clone(), node: host.node.clone(), integration: host.kind.integration_id().to_owned(), planned: host.planned.clone(), op: Some(host.lock_op()?), turn: Some(turn) })
    }

    /// Nothing to lock: open as it should be, or locked there already.
    fn not_needed(mut self) {
        self.op = None;
    }
}

impl Drop for LockAgain {
    fn drop(&mut self) {
        let (Some(op), turn) = (self.op.take(), self.turn.take()) else { return };
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let (files, node, planned, integration) = (self.files.clone(), self.node.clone(), self.planned.clone(), std::mem::take(&mut self.integration));
        handle.spawn(async move {
            said_locked(&integration, files.integration_planned(&node, &planned, op, LOCK_WAIT).await);
            drop(turn);
        });
    }
}

/// A line in the hub's log for a vault its machine did not say it locked.
fn said_locked(integration: &str, answered: Result<IntegrationResult, String>) {
    let why = match answered {
        Ok(IntegrationResult::VaultLocked) => return,
        Ok(IntegrationResult::Refused { reason }) => reason,
        Ok(_) => "the vault's machine answered something else".into(),
        Err(why) => why,
    };
    eprintln!("pill-hub: a {integration} vault was not locked on its machine now (it locks itself at its deadline): {}", why.chars().take(160).collect::<String>());
}

/// Whether a lease part's vault is one the hub opens per lease (Bitwarden,
/// OpenBao): its unlock needs the member's credential.
pub fn is_lease_vault(vault: &VaultScope) -> bool {
    VaultKind::of_integration(&vault.integration).is_some()
}

/// Opens a vault on its machine for one lease part, for `ttl_secs` at most
/// (held to [`VAULT_SESSION_MOST_SECS`]), and shows that part alone
/// unlocked: until when. The credential is dropped (zeroed) once sent.
/// Whatever was open of the vault is shown locked first, as its machine
/// drops it. A vault that did not open, was locked meanwhile, or whose part
/// nobody can answer any more is locked on its machine again.
pub async fn unlock(way: &WayIn, ask: &AskId, part: &str, vault: &VaultScope, credential: SecretString, ttl_secs: u32, verified_via: Option<String>) -> Result<Millis, Rejected> {
    let host = vault_host(way, vault).await.map_err(Rejected::invalid)?;
    let files = files_for(way, &host).map_err(Rejected::invalid)?;
    let ttl_secs = ttl_secs.clamp(1, VAULT_SESSION_MOST_SECS);
    let turn = turn_to_open(way, vault, &host.scope()).await;
    let again = LockAgain::of(&files, &host, turn).map_err(Rejected::invalid)?;
    let host = host_still(way, vault, &host).await.map_err(Rejected::invalid)?;
    let run = vault_run(&host).map_err(Rejected::invalid)?;
    let server = match host.kind {
        VaultKind::Bitwarden => server_of(host.profile.as_ref()),
        VaultKind::OpenBao => None,
    };
    let generation = way.secret_leases.begin_unlock(vault);
    let op = IntegrationOp::VaultUnlock { run, vault_kind: host.kind, credential, ttl_secs, server };
    let secs = match files.integration_planned(&host.node, &host.planned, op, VAULT_WAIT + ANSWER_GRACE).await.map_err(Rejected::invalid)? {
        IntegrationResult::VaultUnlocked { expires_in_secs } => expires_in_secs.clamp(1, ttl_secs),
        IntegrationResult::Refused { reason } => return Err(Rejected::invalid(reason)),
        _ => return Err(Rejected::invalid("the vault's machine answered something else")),
    };
    let until = way.clock.now().saturating_add(i64::from(secs) * 1_000);
    let locked_meanwhile = || Rejected::invalid("the vault was locked while it opened: unlock it again");
    if !way.secret_leases.opened(vault, generation, until, ask, part) {
        return Err(locked_meanwhile());
    }
    let shown = AskSecretLeaseStatus {
        ask: ask.clone(),
        part: part.to_owned(),
        vault_state: Some(VaultLockState::Unlocked),
        vault_unlocked_until: Some(until),
        lease_id: None,
        lease_expires_at: None,
        lease_status: None,
        verified_via,
    };
    if let Err(refused) = secret_leases::send_status(way, shown).await {
        way.secret_leases.forget_unlock(vault, generation);
        return Err(refused);
    }
    // Locked between the two: shown so, last.
    if way.secret_leases.generation(vault) != generation {
        shown_locked(way, ask, part).await;
        return Err(locked_meanwhile());
    }
    // Withdrawn, answered no or no longer asked while it opened: nobody is
    // left to say yes.
    let row = secret_leases::ask_of(way, ask).await;
    let over = row.as_ref().is_none_or(|row| row.state == AskState::Withdrawn || row.part(part).is_none_or(|part| past_a_yes(row, part)));
    if over {
        way.secret_leases.forget_unlock(vault, generation);
        shown_locked(way, ask, part).await;
        return Err(Rejected::invalid("that part is answered or not asked now, or its ask was withdrawn: its vault was locked again"));
    }
    again.not_needed();
    Ok(until)
}

/// Locks a vault on its machine now, as the owner asked (best effort: a
/// machine away has nothing open past its own deadline). Never held up by an
/// unlock or a read under way: those lock it again themselves once they see
/// it was locked. With neither, its turn is held until its machine answered,
/// so an unlock right after is never the one this locks.
pub async fn lock_best_effort(way: &WayIn, vault: &VaultScope) {
    let ordered = async {
        let host = vault_host(way, vault).await?;
        let files = files_for(way, &host)?;
        let _turn = way.secret_leases.turn(&host.scope()).try_lock_owned().ok();
        files.integration_planned(&host.node, &host.planned, host.lock_op()?, LOCK_WAIT).await
    };
    said_locked(&vault.integration, ordered.await);
}

/// Every lease an ask's yes lent from a vault the hub opens per lease,
/// admitted, with its item read now when it is not yet (sealed, or being
/// read). Each read is registered in flight before it starts, so a run
/// taking the lease meanwhile waits for it ([`ready`]).
pub async fn fulfil(way: &Arc<WayIn>, ask: &AskId) {
    secret_leases::admit_answered(way, ask).await;
    let Some(row) = secret_leases::ask_of(way, ask).await else { return };
    let now = way.clock.now();
    for binding in secret_leases::bindings_of(&row, now) {
        if !is_lease_vault(&binding.vault) || !way.secret_leases.begin_fetch(&binding.lease_id) {
            continue;
        }
        let way = way.clone();
        tokio::spawn(async move { fetch_and_seal(&way, binding).await });
    }
    // A part answered no, or no longer asked, while its vault is open for
    // it: locked again at once. One so before is left alone, its vault
    // locked then.
    relock_soon(way, &row, |part| past_a_yes(&row, part));
    let_go_declined(way, &row).await;
}

/// Whether a part's vault is open for nothing: it was answered no, or it is
/// unanswered and its ask takes no unlock for it any more
/// ([`secret_leases::takes_unlock`]), nor may once the questions still open
/// are answered ([`may_yet_be_asked`]).
fn past_a_yes(ask: &Ask, part: &Part) -> bool {
    match &part.answer {
        Some(given) => !matches!(given.value, AnswerValue::Yes),
        None => !secret_leases::takes_unlock(ask, part) && !may_yet_be_asked(ask, part),
    }
}

/// Whether a part an answered ask does not ask now may be asked yet: a
/// question it waits on, or one that question waits on, is asked and not
/// answered. A screen sends the answers one at a time, a required question's
/// first, which answers the ask: a lease behind an optional one after it is
/// not asked in between. One left there locks at its unlock's deadline.
fn may_yet_be_asked(ask: &Ask, part: &Part) -> bool {
    if ask.state != AskState::Answered {
        return false;
    }
    let mut seen: Vec<&str> = vec![part.id.as_str()];
    let mut next: Vec<&str> = part.when.iter().flat_map(|when| when.parts()).collect();
    while let Some(id) = next.pop() {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let Some(on) = ask.part(id) else { continue };
        if on.answer.is_none() && ask.part_is_active(id) {
            return true;
        }
        next.extend(on.when.iter().flat_map(|when| when.parts()));
    }
    false
}

/// An ask withdrawn: its leases ended at once, their material dropped, and
/// each vault open for one of its parts locked again, answered or not.
pub async fn withdrawn(way: &Arc<WayIn>, ask: &AskId) {
    let ended = way.secret_leases.revoke_ask(ask);
    secret_leases::unstage(way, ended.iter().map(|binding| binding.lease_id.as_str()));
    let Some(row) = secret_leases::ask_of(way, ask).await else { return };
    relock_soon(way, &row, |_| true);
    let_go_declined(way, &row).await;
}

/// The vault open for each part `of` picks locked again, apart from its
/// caller: a machine slow to answer never holds up the next answer heard. A
/// part's vault is open when this hub opened it for that part, or (a hub
/// started again remembers none) when the record still shows it unlocked and
/// nothing opened, locked or reads that vault since. An unlock opened for
/// another part is never touched.
fn relock_soon(way: &Arc<WayIn>, row: &Ask, of: impl Fn(&Part) -> bool) {
    let now = way.clock.now();
    for part in row.parts.iter().filter(|part| of(part)) {
        let PartSpec::SecretLease { vault_integration, vault_profile_id, vault_state, vault_unlocked_until, .. } = &part.spec else { continue };
        let vault = VaultScope::of(vault_integration, vault_profile_id.as_ref());
        if !is_lease_vault(&vault) {
            continue;
        }
        let generation = way.secret_leases.generation(&vault);
        let own = way.secret_leases.forget_unlock_of(&vault, &row.id, &part.id);
        let shown_open = *vault_state == Some(VaultLockState::Unlocked);
        let left_open = shown_open && vault_unlocked_until.is_none_or(|until| until > now) && !way.secret_leases.is_open(&vault, now) && way.secret_leases.vault_fetch(&vault).is_none();
        if !own && !shown_open {
            continue;
        }
        let (way, ask, part) = (way.clone(), row.id.clone(), part.id.clone());
        tokio::spawn(async move {
            shown_locked(&way, &ask, &part).await;
            if own || left_open {
                relock(&way, &vault, generation).await;
            }
        });
    }
}

/// A vault locked on its machine in its turn, unless it was opened or
/// locked again since `generation`, or an item of it is being read now (that
/// read locks it itself).
async fn relock(way: &WayIn, vault: &VaultScope, generation: u64) {
    let ordered = async {
        let host = vault_host(way, vault).await?;
        let files = files_for(way, &host)?;
        let _turn = way.secret_leases.turn(&host.scope()).lock_owned().await;
        if way.secret_leases.generation(vault) != generation || way.secret_leases.vault_fetch(vault).is_some() {
            return Ok(IntegrationResult::VaultLocked);
        }
        files.integration_planned(&host.node, &host.planned, host.lock_op()?, LOCK_WAIT).await
    };
    said_locked(&vault.integration, ordered.await);
}

/// A read registered in flight ([`secret_leases::SecretLeaseRegistry::begin_fetch`]):
/// ended when dropped, however its caller went, so a call cancelled halfway
/// never leaves a lease waited for by nobody.
struct InFlight<'a> {
    way: &'a WayIn,
    lease_id: String,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.way.secret_leases.end_fetch(&self.lease_id);
    }
}

/// The one item a lease lends, read from its vault on its machine, which
/// locks the vault again right after. In the vault's turn, and only while
/// the vault is not open for another part (its session would be spent): an
/// unlock of its own, of `generation`, is over once read. A read that failed
/// has the machine told to lock too, as it may never have heard of it; one
/// away, or from before leases, is asked nothing, and the unlock is over all
/// the same.
async fn fetch(way: &WayIn, binding: &LeaseBinding) -> Result<SecretString, String> {
    let host = vault_host(way, &binding.vault).await?;
    let turn = way.secret_leases.turn(&host.scope()).lock_owned().await;
    if way.secret_leases.opened_for_another(&binding.vault, &binding.ask, &binding.part, way.clock.now()) {
        return Err("its vault was opened again, for another lease".into());
    }
    let generation = way.secret_leases.generation(&binding.vault);
    let files = match files_for(way, &host) {
        Ok(files) => files,
        Err(why) => {
            way.secret_leases.forget_unlock(&binding.vault, generation);
            return Err(why);
        }
    };
    let again = LockAgain::of(&files, &host, turn)?;
    let host = match host_still(way, &binding.vault, &host).await {
        Ok(host) => host,
        Err(why) => {
            way.secret_leases.forget_unlock(&binding.vault, generation);
            return Err(why);
        }
    };
    let op = IntegrationOp::VaultFetchItem { run: vault_run(&host)?, vault_kind: host.kind, item_name: binding.item_name.clone(), item_ref: binding.item_ref.clone() };
    let answered = files.integration_planned(&host.node, &host.planned, op, FETCH_WAIT).await;
    way.secret_leases.forget_unlock(&binding.vault, generation);
    match answered? {
        IntegrationResult::VaultItem { value } => {
            again.not_needed();
            if value.len() < VALUE_LEAST {
                return Err(format!("that item is shorter than {VALUE_LEAST} characters, too short to hide from what a run prints"));
            }
            Ok(value)
        }
        IntegrationResult::Refused { reason } => Err(reason),
        _ => Err("the vault's machine answered something else".into()),
    }
}

/// Reads one lease's item and seals it; its part is shown locked again,
/// while its lease stays active. A read that fails ends the lease, revoked,
/// and says nothing secret.
async fn fetch_and_seal(way: &WayIn, binding: LeaseBinding) {
    let in_flight = InFlight { way, lease_id: binding.lease_id.clone() };
    let fetched = fetch(way, &binding).await;
    let now = way.clock.now();
    let sealed = match fetched {
        Ok(value) => {
            let bytes = value.expose().as_bytes().to_vec();
            drop(value);
            way.secret_leases.seal(&binding.lease_id, Sealed::new(bytes), now).map_err(|refused| refused.to_string())
        }
        Err(why) => Err(why),
    };
    if sealed.is_err() {
        secret_leases::settle(way, binding.clone(), SecretLeaseStatus::Revoked);
    }
    // Whoever waits for it is told now: sealed, or ended.
    drop(in_flight);
    let Err(why) = &sealed else {
        shown_locked(way, &binding.ask, &binding.part).await;
        return;
    };
    eprintln!("pill-hub: lease {} was not filled, so it is revoked: {}", binding.lease_id, why.chars().take(160).collect::<String>());
    let revoked = AskSecretLeaseStatus {
        ask: binding.ask.clone(),
        part: binding.part.clone(),
        vault_state: Some(VaultLockState::Locked),
        vault_unlocked_until: None,
        lease_id: Some(binding.lease_id.clone()),
        lease_expires_at: None,
        lease_status: Some(SecretLeaseStatus::Revoked),
        verified_via: None,
    };
    if secret_leases::send_status(way, revoked).await.is_err() {
        // Ended another way meanwhile (expired, revoked): its vault alone.
        shown_locked(way, &binding.ask, &binding.part).await;
    }
}

/// One part shown with its vault locked, its lease left as it is.
async fn shown_locked(way: &WayIn, ask: &AskId, part: &str) {
    let locked = AskSecretLeaseStatus {
        ask: ask.clone(),
        part: part.to_owned(),
        vault_state: Some(VaultLockState::Locked),
        vault_unlocked_until: None,
        lease_id: None,
        lease_expires_at: None,
        lease_status: None,
        verified_via: None,
    };
    if let Err(err) = secret_leases::send_status(way, locked).await {
        eprintln!("pill-hub: a lease part was not shown locked: {err}");
    }
}

/// Every part of a vault that lent nothing yet and is shown unlocked shown
/// locked, on an answered ask too, as the owner's lock does: whatever was
/// open of it no longer is, and a late yes never lends from it.
async fn show_locked(way: &WayIn, vault: &VaultScope) {
    let Ok(asks) = secret_leases::vault_asks(way, &vault.integration).await else { return };
    for ask in asks.into_iter().filter(|ask| ask.state != AskState::Withdrawn) {
        for part in &ask.parts {
            let PartSpec::SecretLease { vault_integration, vault_profile_id, vault_state, .. } = &part.spec else { continue };
            let same = vault.covers(&VaultScope::of(vault_integration, vault_profile_id.as_ref()));
            if same && !part.acted_yes() && *vault_state != Some(VaultLockState::Locked) {
                shown_locked(way, &ask.id, &part.id).await;
            }
        }
    }
}

/// Before a run takes a lease: the lease admitted from the record if the
/// registry does not hold it yet, its item read if it is a vault's and not
/// read yet, and a read in flight waited for, at most [`FETCH_WAIT`].
pub async fn ready(way: &WayIn, ask: &AskId, lease_id: &str) {
    if way.secret_leases.status(lease_id).is_none() {
        secret_leases::admit_answered(way, ask).await;
    }
    // Not read yet (its answer's listener has not run, or the hub started
    // again): read now, here, the run waiting for it.
    if let Some(binding) = way.secret_leases.binding(lease_id).filter(|b| &b.ask == ask && is_lease_vault(&b.vault)) {
        if way.secret_leases.begin_fetch(lease_id) {
            fetch_and_seal(way, binding).await;
            return;
        }
    }
    if let Some(mut waiter) = way.secret_leases.fetch_waiter(lease_id) {
        let _ = tokio::time::timeout(FETCH_WAIT, waiter.wait_for(|done| *done)).await;
    }
}

/// What a run names to take a lease: its ask, its id, and the variable it
/// is given as, where the member's card names none ([`leased_as`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaseAsk {
    pub ask: AskId,
    pub lease_id: String,
    pub env: Option<String>,
    pub target_host: Option<String>,
}

fn lease_ask(value: &Value, what: &str) -> Result<LeaseAsk, String> {
    let Value::Object(map) = value else { return Err(format!("`{what}` is an object: {{ \"ask\", \"lease_id\", \"env\"? }}")) };
    let text = |key: &str| -> Result<Option<String>, String> {
        match map.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if !text.trim().is_empty() => Ok(Some(text.trim().to_owned())),
            Some(_) => Err(format!("`{what}.{key}` is text")),
        }
    };
    if let Some(unknown) = map.keys().find(|key| !["ask", "lease_id", "env", "target_host"].contains(&key.as_str())) {
        return Err(format!("`{what}` has no `{unknown}`"));
    }
    let ask = text("ask")?.ok_or_else(|| format!("`{what}` names its `ask`"))?.parse::<AskId>().map_err(|_| format!("`{what}.ask` is not an ask's id"))?;
    let lease_id = text("lease_id")?.ok_or_else(|| format!("`{what}` names its `lease_id`"))?;
    let env = text("env")?;
    if let Some(env) = &env {
        if !pill_proto::integrations_exec::env_name_ok(env) || pill_proto::integrations_exec::env_reserved(env) {
            return Err(format!("`{what}.env` {env} is not a variable a run may be given"));
        }
    }
    Ok(LeaseAsk { ask, lease_id, env, target_host: text("target_host")? })
}

/// The product feature a hub offers leases under (`pill_proto::features`).
pub const FEATURE: &str = "vault_lease";

/// What a lease named on a hub that does not offer them says.
pub const NOT_OFFERED: &str = "secret leases are not enabled on this hub: `secret_lease` and `secret_leases` are not taken";

/// What an agent is told of a vault, on a hub that does not offer leases
/// ([`FEATURE`]): without where one is unlocked, as it is nowhere there.
pub fn without_unlock_said(text: &str) -> String {
    [pill_proto::integrations::UNLOCKED_IN_INBOX, UNLOCK_NOTE, UNLOCK_NEXT, UNLOCK_FIX].iter().fold(text.to_owned(), |said, unlock| said.replace(unlock, ""))
}

/// [`without_unlock_said`] of what `integration_catalog` and
/// `integration_suggest` say of one integration: a use given but locked
/// (`unavailable`) keeps no `fix`, as there is none.
pub fn leave_out_unlock(fields: &mut serde_json::Map<String, Value>) {
    for key in ["recommend_when", "next"] {
        if let Some(Value::String(said)) = fields.get_mut(key) {
            *said = without_unlock_said(said);
        }
    }
    for one in fields.get_mut("unavailable").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        if one.get("fix").and_then(Value::as_str) == Some(UNLOCK_FIX.trim_start_matches("; ")) {
            one.remove("fix");
        }
    }
}

/// What Bitwarden's `recommend_when` says of its unlock.
const UNLOCK_NOTE: &str = "; the member unlocks the vault in Inbox for one item at a time";

/// What `integration_suggest` says to do next of a locked vault
/// ([`super::next_step`]).
const UNLOCK_NEXT: &str = ": suggest the owner unlock it, in plain words";

/// What a thread given a use of a locked vault is told its owner does
/// (`unavailable_words` in `tools.rs`).
const UNLOCK_FIX: &str = "; the owner unlocks it in Inbox";

/// `integration_exec`'s `secret_lease`, if any.
pub fn exec_lease_arg(args: &Value) -> Result<Option<LeaseAsk>, String> {
    match args.get("secret_lease") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => lease_ask(value, "secret_lease").map(Some),
    }
}

/// `job_start`'s `secret_leases`, taken out of its arguments before the
/// record reads them (none: an empty list).
pub fn take_job_leases(arguments: &mut Value) -> Result<Vec<LeaseAsk>, String> {
    let Some(asked) = arguments.as_object_mut().and_then(|args| args.remove("secret_leases")) else { return Ok(Vec::new()) };
    let leases = match asked {
        Value::Null => Vec::new(),
        Value::Array(items) => items.iter().map(|item| lease_ask(item, "secret_leases[]")).collect::<Result<Vec<_>, _>>()?,
        _ => return Err("`secret_leases` is a list of { \"ask\", \"lease_id\", \"target_host\", \"env\"? }".into()),
    };
    if leases.len() > pill_proto::integrations_exec::EPHEMERAL_SECRETS_MOST {
        return Err(format!("at most {} `secret_leases`", pill_proto::integrations_exec::EPHEMERAL_SECRETS_MOST));
    }
    if let Some((_, twice)) = leases.iter().enumerate().find(|(at, lease)| leases[..*at].iter().any(|earlier| earlier.lease_id == lease.lease_id)) {
        return Err(format!("`secret_leases` names {} twice: a lease is used once, in one variable", twice.lease_id));
    }
    Ok(leases)
}

/// Refuses a lease's own name among `job_start`'s `secrets`, whether it
/// names `secret_leases` or not: the hub alone writes one there
/// ([`stage_job_leases`]), so a job never reaches a lease held for another
/// or gives one under a variable it was not checked for.
pub fn no_lease_among_secrets(arguments: &Value) -> Result<(), String> {
    let named = arguments.get("secrets").and_then(Value::as_object).is_some_and(|secrets| {
        secrets.values().filter_map(Value::as_str).any(|name| {
            let name = name.trim_start();
            name.get(..JOB_LEASE_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(JOB_LEASE_PREFIX))
        })
    });
    if named {
        return Err(format!("`secrets` names no `{JOB_LEASE_PREFIX}…`: give leases as `secret_leases`"));
    }
    Ok(())
}

/// Adds `job_start`'s optional `secret_leases` to its input: the hub takes
/// each lease before the record reads the job ([`take_job_leases`]).
pub fn with_job_leases(input: &mut Value, tool: &str) {
    if tool != "job_start" {
        return;
    }
    let Some(properties) = input.as_object_mut().and_then(|schema| schema.get_mut("properties")).and_then(Value::as_object_mut) else { return };
    // As few bytes as say it: `job_start` is sent whole to every thread, at
    // the edge of its budget (`tests/tool_budgets.rs`). Each lease's fields
    // are checked as it is read ([`lease_ask`]), which names the wrong one.
    properties.insert(
        "secret_leases".into(),
        serde_json::json!({ "type": "array", "items": { "type": "object" }, "description": "Approved, once each: `{ask, lease_id, target_host, env?}`." }),
    );
}

fn refused(refusal: LeaseRefusal) -> String {
    format!("the secret lease was not given: {refusal}")
}

/// The binding a run names, for its own thread, live here and in the
/// record: admitted first, its item not read. A read that fails ends the
/// lease ([`fetch_and_seal`]), so it waits until the run's machine is known
/// to be there. Never another thread's or another ask's.
async fn binding_for(way: &WayIn, thread: &ThreadId, asked: &LeaseAsk) -> Result<LeaseBinding, String> {
    if way.secret_leases.status(&asked.lease_id).is_none() {
        secret_leases::admit_answered(way, &asked.ask).await;
    }
    let binding = way.secret_leases.binding(&asked.lease_id).ok_or_else(|| refused(LeaseRefusal::Unknown))?;
    if binding.ask != asked.ask {
        return Err(refused(LeaseRefusal::Unknown));
    }
    if &binding.thread != thread {
        return Err(refused(LeaseRefusal::WrongThread));
    }
    // Ended already: said now, before anything is started for it.
    if binding.expires_at <= way.clock.now() {
        return Err(refused(LeaseRefusal::Expired));
    }
    if let Some(ended) = way.secret_leases.status(&asked.lease_id).filter(|status| status.is_settled()) {
        return Err(refused(LeaseRefusal::of(ended)));
    }
    secret_leases::live_still(way, &binding).await.map_err(refused)?;
    Ok(binding)
}

/// The variable a run is given a lease as: the one the member's card showed
/// them, never another a run names since; the run's own word where the card
/// names none.
fn leased_as(shown: Option<&str>, named: Option<&str>, missing: &str) -> Result<String, String> {
    match (shown, named) {
        (Some(shown), Some(named)) if shown != named => Err(format!("the secret lease was approved as {shown}, not {named}: leave its `env` out, or ask for a new lease")),
        (Some(env), _) | (None, Some(env)) => Ok(env.to_owned()),
        (None, None) => Err(missing.to_owned()),
    }
}

/// Whether a run of `thread` could be given a lease now, with nothing
/// taken: live, its own thread's and host's, its item read already (or read
/// now, waited for).
pub(crate) async fn could_take(way: &WayIn, thread: &ThreadId, asked: &LeaseAsk, host: &str) -> Result<(), String> {
    secret_leases::could_take(way, &asked.ask, &asked.lease_id, thread, host).await.map_err(refused)?;
    if !way.secret_leases.is_sealed(&asked.lease_id) {
        return Err(NEVER_READ.into());
    }
    Ok(())
}

/// What a lease of a vault nothing reads for it says: refused before it is
/// spent.
const NEVER_READ: &str = "the secret lease was not given: its item was never read from the vault";

/// The values every lease of a run lends, each with its host, taken once for
/// its own thread, as text: all of them or none. None sealed (its vault never
/// read) or not text fails closed.
pub(crate) async fn take_all(way: &WayIn, thread: &ThreadId, asked: &[(&LeaseAsk, &str)]) -> Result<Vec<SecretString>, String> {
    for (one, host) in asked {
        could_take(way, thread, one, host).await?;
    }
    let wanted: Vec<(&AskId, &str, &str)> = asked.iter().map(|(one, host)| (&one.ask, one.lease_id.as_str(), *host)).collect();
    let taken = secret_leases::take_all_for_run(way, thread, &wanted).await.map_err(refused)?;
    taken
        .into_iter()
        .map(|sealed| -> Result<SecretString, String> {
            let sealed = sealed.ok_or(NEVER_READ)?;
            let text = std::str::from_utf8(sealed.expose()).map_err(|_| "the secret lease was not given: its item is not text".to_owned())?;
            Ok(SecretString::new(text))
        })
        .collect()
}

/// The one integration a lease's part names to use it, if it names one.
async fn target_integration(way: &WayIn, binding: &LeaseBinding) -> Result<Option<String>, String> {
    let row = secret_leases::ask_of(way, &binding.ask).await.ok_or_else(|| refused(LeaseRefusal::Unknown))?;
    Ok(row.part(&binding.part).and_then(|part| match &part.spec {
        PartSpec::SecretLease { target_integration, .. } => target_integration.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned),
        _ => None,
    }))
}

/// A lease's host without the port it may name (`api.cloudflare.com:443`):
/// a run's allowed hosts name none.
fn bare_host(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

/// The built-ins whose program may leave behind a process, or a container,
/// that keeps its run's environment after the run: a leased value would stay
/// there, past the one run it was lent. Found in each one's audit
/// (`plugins/integrations/<id>/AUDIT.md`) and its program's own source:
/// `agent-browser` starts a browser daemon (`setsid`), `blender` its
/// `ba-daemon`, `your-browser` its `bsk` service, `flyctl` its WireGuard
/// agent (`agent run`, in a group of its own for `ssh console`), `comfyui` a
/// detached refresh of its template cache, `shopify` a detached
/// `notifications list` before nearly every command, and `docker` hands
/// variables to containers its engine keeps, on disk too.
const LEAVES_A_PROCESS: &[&str] = &["agent-browser", "blender", "comfyui", "docker", "flyctl", "shopify", "your-browser"];

/// Why `integration` is never given a lease, where its program may keep it
/// after its run ([`LEAVES_A_PROCESS`]).
fn leaves_a_process(integration: &str) -> Option<String> {
    LEAVES_A_PROCESS
        .iter()
        .any(|id| id.eq_ignore_ascii_case(integration.trim()))
        .then(|| format!("{integration} may leave a program running that would keep the leased value after this call: a secret lease is never given to it"))
}

/// Why a vault's own run is never given a lease.
pub(super) fn vault_takes_none(name: &str) -> String {
    format!("{name} is read for a lease by the hub alone: a lease is given to the run that uses it")
}

/// Why a read-only run of an integration that lists no read-only commands is
/// never given a lease ([`read_only_unlisted`]): its sign-in alone, or its
/// program where it has none, keeps it to reads, and a leased value could
/// write past either. Said with what to do instead: a run above read-only
/// only where `entry` offers one.
pub(super) fn read_only_takes_none(entry: &Entry) -> String {
    let name = entry.name();
    let above = if runs_above_read_only(entry) { "run it above read-only, on a profile and with a grant above it (`integration_request_access` asks for more), or " } else { "" };
    format!("{name} lists no read-only commands, so only its sign-in or the program itself keeps a read-only run to reads, and a leased value could write past that: a secret lease is never given to a read-only run of it. Instead, {above}ask for the lease with `target_integration` left out and use it in a `job_start`")
}

/// Whether `entry` offers any level above read-only.
fn runs_above_read_only(entry: &Entry) -> bool {
    super::effective_tier(entry, CapabilityTier::Admin) != Some(CapabilityTier::ReadOnly)
}

/// Why no run of `entry` could ever be given a leased value, or none in
/// `env`: what its manifest alone settles, whatever its profile, its call or
/// its machine. A program that may keep it, a vault, an MCP server and one
/// that offers read-only alone with no list of reads
/// ([`read_only_takes_none`]) take none. Any other is held to the run's own check
/// ([`ephemeral_env_reserved`]) with only its program and its secrets'
/// variables. A run sets more, checked as it is made ([`lease_for_exec`]):
/// what its manifest overrides (`runtime.env_overrides`) and what its
/// profile adds, none of them named as a leased value's variable is in any
/// built-in. None too for a name the record refuses of any integration, or
/// one longer than it takes ([`SECRET_ENV_MOST`]), with words of its own
/// ([`lease_env_never_taken`]).
fn never_takes(entry: &Entry, env: Option<&str>) -> Option<String> {
    let name = entry.name();
    if let Some(why) = leaves_a_process(&entry.id) {
        return Some(why);
    }
    if VaultKind::of_integration(&entry.id).is_some() {
        return Some(vault_takes_none(name));
    }
    if super::is_mcp(entry) {
        return Some(format!("{name} is an MCP server, used through its MCP tools: a secret lease is given to a program's run or a job, never to it"));
    }
    if !runs_above_read_only(entry) && read_only_unlisted(&entry.tier_rules(), CapabilityTier::ReadOnly, CapabilityTier::Admin) {
        return Some(read_only_takes_none(entry));
    }
    let env = env.filter(|env| env.len() <= SECRET_ENV_MOST && env_name_ok(env) && !lease_env_never_taken(Some(&entry.id), env))?;
    let run = IntegrationRunSpec {
        integration_id: entry.id.clone(),
        program: entry.manifest.runtime.command().trim().to_owned(),
        secret_envs: entry.manifest.secret_envs().into_iter().collect(),
        ..IntegrationRunSpec::default()
    };
    if !ephemeral_env_reserved(&run, env) {
        return None;
    }
    let why = if run.secret_envs.iter().any(|own| own.eq_ignore_ascii_case(env)) { "is what it signs in with, kept with its profile" } else { "is a setting of its own" };
    Some(format!("{name} is never given a leased value as {env}, which {why}: use its profile's own sign-in, name another `env`, or leave `target_integration` out and use the lease in a `job_start`"))
}

/// Whether every run of a manifest reaches the hosts it names and no other:
/// a built-in whose profiles add none ([`super::profiles_add_no_host`]).
/// Never a plugin of the owner's, whose manifest may change before the run.
fn hosts_are_fixed(manifest: &IntegrationManifest) -> bool {
    manifest.built_in && manifest.tier != super::IntegrationTier::Custom && super::profiles_add_no_host(manifest)
}

/// How many of an integration's hosts a refusal names.
const HOSTS_SAID: usize = 8;

/// Why no run of `entry` could ever use a lease for `target_host`: the run's
/// own check ([`lease_for_exec`]) against the hosts its manifest names,
/// where those are all it ever reaches ([`hosts_are_fixed`]). Where a
/// profile may add one, it is checked as the run is made. None too for a
/// host the record refuses, with words of its own ([`target_host_checked`]).
fn never_reaches(entry: &Entry, target_host: &str) -> Option<String> {
    if !hosts_are_fixed(&entry.manifest) {
        return None;
    }
    let host = target_host_checked(target_host)?;
    let hosts = super::manifest_hosts(&entry.manifest);
    if host_matches_allowlist(bare_host(&host), &hosts) {
        return None;
    }
    let name = entry.name();
    if hosts.is_empty() {
        return Some(format!("the secret lease is for {host}, and {name} names no host it reaches: leave `target_integration` out and use the lease in a `job_start`"));
    }
    let more = match hosts.len().saturating_sub(HOSTS_SAID) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let said = hosts.iter().take(HOSTS_SAID).map(String::as_str).collect::<Vec<_>>().join(", ");
    Some(format!("the secret lease is for {host}, which {name} does not reach (it reaches {said}{more}): name the `target_host` it is used on there, or leave `target_integration` out and use the lease in a `job_start`"))
}

/// Refuses a `secret_lease` part lent to one integration no run of which
/// could take it, as an ask is raised: one not in the catalog, one that
/// takes no lease or not in that variable ([`never_takes`]), or one that
/// never reaches its host ([`never_reaches`]). Nor one to an integration the
/// ask's `thread` may use only at a level whose runs take none
/// ([`super::tools::held_to_reads_alone`]); a thread given no use of it yet
/// may still ask for both. That is read for the member, or for an `actor`
/// thread the record lets ask for it (`SqliteStore::thread_may_ask_for`):
/// any other's ask is left to the record's refusal, which tells nothing of
/// the thread named. The record, which reads no manifest, would raise it,
/// and the member would approve it in vain. (An ask's change is given no
/// lease at all: the record refuses it.) An id that is no integration's as
/// it is given (a space around it is enough) is the record's to refuse.
/// Nothing is said on a hub that offers no leases ([`FEATURE`]): a run or a
/// job there is told that first ([`NOT_OFFERED`]).
pub(crate) async fn check_targets(way: &WayIn, actor: &Actor, thread: Option<&ThreadId>, parts: &[NewPart]) -> Result<(), Rejected> {
    if !way.offers_feature(FEATURE) {
        return Ok(());
    }
    // The thread it is for, and who must answer for it: left out, the
    // calling thread, as the record reads it.
    let (asker, thread) = match actor {
        Actor::Member { .. } => (None, thread),
        Actor::Thread { thread: asker } => (Some(asker), thread.or(Some(asker))),
        _ => (None, None),
    };
    // Read once, and only where a part names a target.
    let mut known = None;
    for part in parts {
        let PartSpec::SecretLease { target_integration: Some(target), target_host, env, .. } = &part.spec else { continue };
        // As given, which is how the record checks it.
        if !integration_id_ok(target) {
            continue;
        }
        // As the record keeps it, and the run is looked up.
        let target = target.to_ascii_lowercase();
        let known = known.get_or_insert_with(|| way.custom_plugins.for_agents());
        let Some(entry) = known.get(&target) else {
            return Err(Rejected::invalid(format!("no integration `{target}` in the catalog: `integration_catalog` lists them. Name one of them as `target_integration`, or leave it out and use the lease in a `job_start`")));
        };
        if let Some(why) = never_takes(entry, env.as_deref()).or_else(|| never_reaches(entry, target_host)) {
            return Err(Rejected::invalid(why));
        }
        let Some(thread) = thread.filter(|_| entry.tier_rules().read_only.is_none()) else { continue };
        let (id, asker, of, now) = (thread.clone(), asker.cloned(), entry.clone(), way.clock.now());
        let held = way.record.read(move |store| {
            if let Some(asker) = &asker {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(false) };
                if !store.thread_may_ask_for(asker, &row)? {
                    return Ok(false);
                }
            }
            super::tools::held_to_reads_alone(store, &id, &target, &of, now)
        });
        if held.await.map_err(|err| Rejected::Failed { error: err.to_string() })? {
            return Err(Rejected::invalid(read_only_takes_none(entry)));
        }
    }
    Ok(())
}

/// One `integration_exec` lease checked, neither read nor taken yet: its
/// binding and the variable it is given as. Never for a program that may keep
/// it after its run ([`LEAVES_A_PROCESS`]). Its binding is this thread's and
/// live, its integration (when the part names one) is this call's, its host
/// is one this run may reach (its `allowed_hosts`), and its variable is one
/// the machine takes a leased value in ([`ephemeral_env_reserved`], the
/// machine's own check). Nothing of the machine it runs on is asked.
pub(super) async fn check_exec_lease(way: &WayIn, thread: &ThreadId, asked: &LeaseAsk, integration: &str, run: &IntegrationRunSpec) -> Result<(LeaseBinding, String), String> {
    if let Some(why) = leaves_a_process(integration) {
        return Err(why);
    }
    let binding = binding_for(way, thread, asked).await?;
    if let Some(target) = target_integration(way, &binding).await? {
        if !target.eq_ignore_ascii_case(integration) {
            return Err(format!("the secret lease is for {target}, not {integration}"));
        }
    }
    if !host_matches_allowlist(bare_host(&binding.target_host), &run.allowed_hosts) {
        return Err(format!("the secret lease is for {}, which {integration} does not reach", binding.target_host));
    }
    let env = leased_as(binding.env.as_deref(), asked.env.as_deref(), "the secret lease names no variable: give `secret_lease.env`")?;
    if !pill_proto::integrations_exec::env_name_ok(&env) || ephemeral_env_reserved(run, &env) {
        return Err(format!("{env} is not a variable a leased value may be given as here: it is set already, or its name does not say it holds a credential. Ask for a lease as one ending in KEY, TOKEN, SECRET, PASSWORD, PASSPHRASE or PAT, or as `LEASED_VALUE`"));
    }
    Ok((binding, env))
}

/// `integration_exec`'s `secret_lease`, checked ([`check_exec_lease`]) and
/// taken: the variable and value the run is given. The lease is used once, so
/// it is taken last: once the machine gives a run a leased value and is there
/// to be sent it, its item is read, which may take a while, and the run is
/// `still` one its thread may make.
pub async fn lease_for_exec(
    way: &WayIn,
    thread: &ThreadId,
    asked: &LeaseAsk,
    integration: &str,
    run: &IntegrationRunSpec,
    node: &NodeId,
    still: impl std::future::Future<Output = Result<(), String>>,
) -> Result<(String, SecretString), String> {
    let (binding, env) = check_exec_lease(way, thread, asked, integration, run).await?;
    let files = way.files().ok_or("the hub is still starting: retry")?;
    match check_feature_or_away(|| way.outbox.connected(node), || files.opens_vault_leases(node)) {
        FeatureGate::Supported => {}
        FeatureGate::Away => return Err(format!("{} is away: the secret lease is kept for when it is back", files.name_of(node))),
        FeatureGate::Unsupported => return Err(format!("{} runs a pill.dev from before vault secret leases: update pill.dev on that machine, then retry", files.name_of(node))),
    }
    // Its item read only now, which may take a while; then whether the run
    // may still be made and the machine is still there, last of all before
    // the lease is spent.
    could_take(way, thread, asked, &binding.target_host).await?;
    still.await?;
    if !way.outbox.connected(node) {
        return Err(format!("{} is away: the secret lease is kept for when it is back", files.name_of(node)));
    }
    let value = take_all(way, thread, &[(asked, binding.target_host.as_str())]).await?.pop().ok_or(NEVER_READ)?;
    Ok((env, value))
}

/// One `job_start` lease checked, neither read nor taken yet: its binding
/// and the variable it is given as. `target_host` must be the lease's own,
/// and one the member lent to an integration is never a job's, whose command
/// could be anything.
async fn check_job_lease(way: &WayIn, thread: &ThreadId, asked: &LeaseAsk) -> Result<(LeaseBinding, String), String> {
    let binding = binding_for(way, thread, asked).await?;
    if let Some(target) = target_integration(way, &binding).await? {
        return Err(format!("the secret lease is for {target} alone: use it with `integration_exec`, never in a job"));
    }
    let host = asked.target_host.as_deref().ok_or("each of `secret_leases` names its `target_host`")?;
    if !secret_leases::same_host(&binding, host) {
        return Err(refused(LeaseRefusal::WrongHost));
    }
    let env = leased_as(binding.env.as_deref(), asked.env.as_deref(), "a secret lease names no variable: give its `env`")?;
    if !pill_proto::integrations_exec::env_name_ok(&env) || pill_proto::integrations_exec::job_lease_env_reserved(&env) {
        return Err(format!("{env} is not a variable a leased value may be given as"));
    }
    Ok((binding, env))
}

/// `job_start`'s `secret_leases` (taken out of `arguments` already): every
/// lease checked live, then the machine it runs on checked to give a job its
/// environment, then each one's item read, then each held for the job alone
/// ([`crate::jobs::Jobs::stage_leases`], `by` the command that starts it),
/// its variable recorded in the job's
/// `secrets` under `lease:<lease_id>` (a name, never a value). None is taken
/// here: each is as its job starts, so a job the record refuses, or that is
/// still asked of the member, spends nothing.
pub async fn stage_job_leases(way: &Arc<WayIn>, thread: &ThreadId, by: &str, leases: &[LeaseAsk], arguments: &mut Value) -> Result<(), String> {
    no_lease_among_secrets(arguments)?;
    if leases.is_empty() {
        return Ok(());
    }
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let jobs = files.jobs().cloned().ok_or("the hub is still starting: retry")?;
    // A lease is one thread's: never for a job started for another.
    if arguments.get("thread").and_then(Value::as_str).is_some_and(|of| of != thread.as_str()) {
        return Err("a secret lease is given only to a job of the thread it was lent".into());
    }
    let in_sandbox = arguments.get("sandbox").is_some_and(Value::is_object);
    // The machine it runs on, and whether the call names it; none in a sandbox.
    let machine = if in_sandbox {
        None
    } else {
        let named = arguments.get("node").and_then(Value::as_str).and_then(|node| node.parse::<NodeId>().ok());
        let is_named = named.is_some();
        let node = named.or_else(|| way.transcripts.view(thread).and_then(|view| view.runner())).ok_or("this thread isn't on a machine yet: start it once first")?;
        Some((node, is_named))
    };
    let Some(args) = arguments.as_object_mut() else { return Err("`job_start` takes an object".into()) };
    let secrets = args.entry("secrets").or_insert_with(|| Value::Object(serde_json::Map::new()));
    if secrets.is_null() {
        *secrets = Value::Object(serde_json::Map::new());
    }
    let Some(secrets) = secrets.as_object_mut() else { return Err("`secrets` is an object of variables to kept secrets' names".into()) };
    let mut checked = Vec::with_capacity(leases.len());
    for asked in leases {
        let (binding, env) = check_job_lease(way, thread, asked).await?;
        // In any case, as the record compares them: a kept secret's variable
        // may be in small letters, and Windows reads both as one.
        if secrets.keys().chain(checked.iter().map(|(_, _, e): &(&LeaseAsk, LeaseBinding, String)| e)).any(|other| other.eq_ignore_ascii_case(&env)) {
            return Err(format!("`{env}` is given twice"));
        }
        checked.push((asked, binding, env));
    }
    // Its machine only now, so a lease that is over is said to be, never
    // kept for later. One the call names that this thread does not reach,
    // paired or not, is left for the record to refuse as one not there:
    // whether it is connected, or what it runs, is never said, and no
    // vault is read for it.
    let mut to_read = true;
    if let Some((node, is_named)) = machine {
        let told = !is_named || files.machine_reachable_for(&way.record, &Actor::Thread { thread: thread.clone() }, &node).await.is_ok();
        if told {
            match check_feature_or_away(|| way.outbox.connected(&node), || jobs.gives_job_env(&node)) {
                FeatureGate::Supported => {}
                FeatureGate::Away => return Err("its machine is away: the secret lease is kept for when it is back".into()),
                FeatureGate::Unsupported => return Err("its machine runs a pill.dev from before jobs were given secrets: update pill.dev on it, then retry".into()),
            }
        }
        to_read = told;
    }
    // Their items last: a read that fails ends its lease, so none is tried
    // for a machine that is not there to be given it.
    if to_read {
        for (asked, binding, _) in &checked {
            could_take(way, thread, asked, &binding.target_host).await?;
        }
    }
    jobs.stage_leases(way, thread, by, checked.iter().map(|(asked, binding, _)| ((*asked).clone(), binding.expires_at)).collect())?;
    for (_, binding, env) in checked {
        secrets.insert(env, Value::String(format!("{JOB_LEASE_PREFIX}{}", binding.lease_id)));
    }
    Ok(())
}

/// `job_start`'s `secret_leases` named in `arguments` as they were for a
/// command the record took already (`tools`: its idempotency key given
/// again): the very same words, with nothing checked, held or read, so the
/// record gives back the job it made. The leases are that job's, spent or
/// not.
pub async fn name_job_leases_again(way: &WayIn, leases: &[LeaseAsk], arguments: &mut Value) {
    let mut named = Vec::with_capacity(leases.len());
    for asked in leases {
        let env = match &asked.env {
            Some(env) => Some(env.clone()),
            None => secret_leases::ask_of(way, &asked.ask).await.and_then(|row| {
                row.parts.iter().find_map(|part| match &part.spec {
                    PartSpec::SecretLease { lease_id: Some(id), env, .. } if *id == asked.lease_id => env.clone(),
                    _ => None,
                })
            }),
        };
        named.extend(env.map(|env| (env, Value::String(format!("{JOB_LEASE_PREFIX}{}", asked.lease_id)))));
    }
    let Some(args) = arguments.as_object_mut() else { return };
    let secrets = args.entry("secrets").or_insert(Value::Null);
    if secrets.is_null() {
        *secrets = Value::Object(serde_json::Map::new());
    }
    if let Some(secrets) = secrets.as_object_mut() {
        secrets.extend(named);
    }
}

/// The leases held for each job `row` asks the member for that he said no
/// to (every one, once the ask is withdrawn), let go at once: his yes to
/// the lease may still be used for another. Only while they are held for
/// the command that asked it.
async fn let_go_declined(way: &WayIn, row: &Ask) {
    let declined: std::collections::BTreeSet<&str> = row
        .parts
        .iter()
        .filter(|part| row.state == AskState::Withdrawn || part.answer.as_ref().is_some_and(|given| !matches!(given.value, AnswerValue::Yes | AnswerValue::Always { .. })))
        .filter_map(|part| match &part.spec {
            PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
                Command::JobStart(start) => Some(start),
                _ => None,
            },
            _ => None,
        })
        .flat_map(|start| start.secrets.values().filter_map(|name| name.strip_prefix(JOB_LEASE_PREFIX)))
        .collect();
    if declined.is_empty() {
        return;
    }
    let ask = RowRef::new(RowKind::Ask, row.id.to_string());
    let asked = way.record.read(move |store| store.events_of_kinds(&ask, &[EventKind::AskRaised])).await.unwrap_or_default().into_iter().next();
    if let (Some(Cause::Command { id }), Some(jobs)) = (asked.map(|event| event.cause), way.files().and_then(|files| files.jobs())) {
        jobs.unstage_declined(&id, &declined);
    }
}

/// Approved leases on a hub of their own, their items sealed by hand (a
/// vault nothing here reads), for the tests of what spends one.
#[cfg(test)]
pub(crate) mod lent {
    use super::*;
    use serde_json::json;

    pub(crate) struct Lent {
        pub hub: crate::Hub,
        pub way: Arc<WayIn>,
        pub member: Actor,
        pub thread: ThreadId,
        pub leases: Vec<LeaseAsk>,
        pub clock: Arc<crate::ManualClock>,
        pub dir: std::path::PathBuf,
    }

    impl Lent {
        /// One lease of `thread` for each of `items`, its value, given as
        /// `API<n>_KEY` from 0.
        pub(crate) async fn new(name: &str, thread: &ThreadId, items: &[&str]) -> Lent {
            Lent::on(name, thread, items, true).await
        }

        /// [`Lent::new`], on a hub that offers leases ([`FEATURE`]) or not.
        pub(crate) async fn on(name: &str, thread: &ThreadId, items: &[&str], offered: bool) -> Lent {
            let lent = Lent::made(name, thread, &Lent::numbered(items.len()), offered, "api.example.com").await;
            for (lease, item) in lent.leases.iter().zip(items) {
                lent.read(lease, item);
            }
            lent
        }

        /// As [`Lent::new`], its leases for `host`.
        pub(crate) async fn to(name: &str, thread: &ThreadId, host: &str, items: &[&str]) -> Lent {
            let lent = Lent::made(name, thread, &Lent::numbered(items.len()), true, host).await;
            for (lease, item) in lent.leases.iter().zip(items) {
                lent.read(lease, item);
            }
            lent
        }

        /// The value of `lease`, read from its vault.
        pub(crate) fn read(&self, lease: &LeaseAsk, item: &str) {
            self.way.secret_leases.seal(&lease.lease_id, Sealed::new(item.as_bytes().to_vec()), self.way.clock.now()).unwrap();
        }

        /// As [`Lent::new`], `items` leases with nothing read for them yet.
        pub(crate) async fn unread(name: &str, thread: &ThreadId, items: usize) -> Lent {
            Lent::made(name, thread, &Lent::numbered(items), true, "api.example.com").await
        }

        /// As [`Lent::new`], one lease given as each of `envs` (empty: its
        /// card names no variable).
        pub(crate) async fn given_as(name: &str, thread: &ThreadId, envs: &[&str]) -> Lent {
            let lent = Lent::made(name, thread, &envs.iter().map(|env| (*env).to_owned()).collect::<Vec<_>>(), true, "api.example.com").await;
            for lease in &lent.leases {
                lent.read(lease, "app-key-value");
            }
            lent
        }

        fn numbered(items: usize) -> Vec<String> {
            (0..items).map(|n| format!("API{n}_KEY")).collect()
        }

        async fn made(name: &str, thread: &ThreadId, envs: &[String], offered: bool, host: &str) -> Lent {
            let dir = std::env::temp_dir().join(format!("pill-hub-ni-w4-lent-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(&dir);
            config.features_override = (!offered).then(|| format!("-{FEATURE}"));
            // The member's yes below wakes the thread, on his direct word.
            // That turn gathers for a day, so it never begins in a test, and
            // what a test does next never depends on whether it has. Longer
            // than any test moves the clock.
            config.gather_ms = 86_400_000;
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
            let way = hub.way.clone();
            let member = Actor::Member { member: owner };
            way.send(member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
            way.send(member.clone(), None, "thread.create", json!({ "id": thread, "title": "Deploy", "harness": "a-harness" }), vec![]).await.unwrap();
            let named = |env: &String| (!env.is_empty()).then(|| env.clone());
            let parts: Vec<Value> = envs
                .iter()
                .enumerate()
                .map(|(n, env)| json!({ "kind": "secret_lease", "vault_integration": "keeper", "item_name": format!("Key {n}"), "target_host": host, "ttl_secs": 600, "why": "Rotate the key", "env": named(env) }))
                .collect();
            let raised = way.send(Actor::Thread { thread: thread.clone() }, None, "ask.raise", json!({ "thread": thread, "title": "Lend the app keys?", "context": "Rotating the app key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": parts }), vec![]).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            let ask = ask.id;
            way.send(member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1" }), vec![]).await.unwrap();
            let mut leases = Vec::new();
            for (n, env) in envs.iter().enumerate() {
                let part = format!("p{}", n + 1);
                way.send(member.clone(), None, "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
                secret_leases::admit_answered(&way, &ask).await;
                let row = secret_leases::ask_of(&way, &ask).await.unwrap();
                let PartSpec::SecretLease { lease_id: Some(lease_id), .. } = &row.part(&part).unwrap().spec else { panic!() };
                leases.push(LeaseAsk { ask: ask.clone(), lease_id: lease_id.clone(), env: named(env), target_host: Some(host.to_owned()) });
            }
            Lent { hub, way, member, thread: thread.clone(), leases, clock, dir }
        }

        /// Every lease, as [`crate::jobs::Jobs::stage_leases`] holds them.
        pub(crate) fn staged(&self) -> Vec<(LeaseAsk, i64)> {
            self.leases.iter().map(|lease| (lease.clone(), 1_900_000_600_000)).collect()
        }

        /// A job's `secrets` naming every lease, as the hub writes them.
        pub(crate) fn secrets(&self) -> std::collections::BTreeMap<String, String> {
            self.leases.iter().map(|lease| (lease.env.clone().unwrap(), format!("{JOB_LEASE_PREFIX}{}", lease.lease_id))).collect()
        }

        /// Where each stands on the record.
        pub(crate) async fn statuses(&self) -> Vec<Option<SecretLeaseStatus>> {
            let row = secret_leases::ask_of(&self.way, &self.leases[0].ask).await.unwrap();
            row.parts
                .iter()
                .map(|part| match &part.spec {
                    PartSpec::SecretLease { lease_status, .. } => *lease_status,
                    _ => None,
                })
                .collect()
        }

        pub(crate) fn end(self) {
            drop(self.hub);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::lent::Lent;
    use super::*;
    use crate::clock::Clock as _;
    use crate::custom_plugins::{sha256_of, CustomPluginState, StoredCustomPlugin};
    use serde_json::json;

    #[test]
    fn a_credential_is_text_within_its_bounds_and_never_said() {
        assert_eq!(credential_arg(&json!({})).unwrap().map(|c| c.len()), None);
        let given = credential_arg(&json!({ "credential": "correct horse" })).unwrap().unwrap();
        assert_eq!(given.expose(), "correct horse");
        assert!(!format!("{given:?}").contains("horse"));
        let long = "x".repeat(CREDENTIAL_MOST + 1);
        let err = credential_arg(&json!({ "credential": long })).unwrap_err();
        assert!(!err.contains("xxxx"), "{err}");
        assert!(credential_arg(&json!({ "credential": "  " })).is_err());
        assert!(credential_arg(&json!({ "credential": 7 })).is_err());
    }

    /// A vault with no profile is never said to have lost one.
    #[test]
    fn a_vault_kept_otherwise_by_its_turn_names_a_profile_only_where_it_had_one() {
        assert_eq!(moved_meanwhile("OpenBao", true), "OpenBao's profile was removed or moved while its vault waited its turn: try again");
        assert_eq!(moved_meanwhile("OpenBao", false), "OpenBao was disconnected, moved or given a profile while its vault waited its turn: try again");
    }

    #[test]
    fn a_bitwarden_server_is_an_https_address_and_never_a_flag() {
        assert!(bitwarden_server_ok("https://vault.bitwarden.eu").is_ok());
        for bad in ["http://vault.example", "-https://x", "https://a b", "https://", "vault.bitwarden.eu", "https://x\n--raw", "https://me:pw@vault.example", "https://vault.example/?x=1", "https://vault.example/#x", "https:///x"] {
            assert!(bitwarden_server_ok(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn lease_args_are_checked_and_taken_out_before_the_record_reads_a_job() {
        let ask = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let asked = exec_lease_arg(&json!({ "secret_lease": { "ask": ask, "lease_id": "slse_1", "env": "CF_API_TOKEN" } })).unwrap().unwrap();
        assert_eq!((asked.lease_id.as_str(), asked.env.as_deref()), ("slse_1", Some("CF_API_TOKEN")));
        assert!(exec_lease_arg(&json!({})).unwrap().is_none());
        assert!(exec_lease_arg(&json!({ "secret_lease": { "ask": ask, "lease_id": "slse_1", "env": "PATH" } })).is_err(), "a reserved variable");
        assert!(exec_lease_arg(&json!({ "secret_lease": { "ask": "nope", "lease_id": "slse_1" } })).is_err());
        assert!(exec_lease_arg(&json!({ "secret_lease": { "ask": ask, "lease_id": "slse_1", "value": "x" } })).is_err(), "no other field");
        let mut args = json!({ "command": "make", "secret_leases": [{ "ask": ask, "lease_id": "slse_2", "target_host": "api.cloudflare.com" }] });
        let leases = take_job_leases(&mut args).unwrap();
        assert_eq!(leases.len(), 1);
        assert!(args.get("secret_leases").is_none(), "the record never reads it");
        let mut twice = json!({ "secret_leases": [{ "ask": ask, "lease_id": "slse_2" }, { "ask": ask, "lease_id": "slse_2", "env": "OTHER" }] });
        assert!(take_job_leases(&mut twice).unwrap_err().contains("twice"));
        let mut none = json!({ "command": "make" });
        assert!(take_job_leases(&mut none).unwrap().is_empty());
        let mut bad = json!({ "secret_leases": "slse_2" });
        assert!(take_job_leases(&mut bad).is_err());
        assert!(is_job_lease("lease:slse_2") && !is_job_lease("GH_TOKEN"));
    }

    #[test]
    fn the_tools_say_their_lease_fields() {
        let mut input = json!({ "type": "object", "properties": {} });
        with_job_leases(&mut input, "job_start");
        assert_eq!(input["properties"]["secret_leases"]["type"], "array");
        // The one place a thread reads what each lease names.
        let said = input["properties"]["secret_leases"]["description"].as_str().unwrap();
        assert!(["ask", "lease_id", "target_host", "env?"].iter().all(|field| said.contains(field)), "{said}");
        let mut other = json!({ "type": "object", "properties": {} });
        with_job_leases(&mut other, "integration_exec");
        assert!(other["properties"].get("secret_leases").is_none());
    }

    /// What the stand-in machine was sent, by kind, and the values it saw
    /// (for the test alone: a real machine never says them back).
    #[derive(Default)]
    struct Seen {
        ops: Vec<&'static str>,
        credentials: Vec<String>,
        ephemeral: Vec<(String, String)>,
        /// Whether it was ever asked to read an item while it held back.
        waited_on: bool,
        /// The words of each owner's step it ran, and the server its `bw`
        /// says it is set to.
        steps: Vec<Vec<String>>,
        server: String,
        /// Whether its vault is open: one read spends it, as a node's does.
        open: bool,
        /// Whether it holds back what it reads, until this is off again.
        slow: bool,
    }

    /// The machine that keeps the vault, answering each vault order the hub
    /// sends it over its line, as a node would: an unlock's session reads one
    /// item and is gone. A credential of `slow` opens only after a while,
    /// past any lock that came meanwhile.
    fn stand_in(way: &Arc<WayIn>, node: &NodeId, item: &'static str) -> Arc<std::sync::Mutex<Seen>> {
        stand_in_on(way, node, 1, item)
    }

    /// [`stand_in`], on its machine's connection `conn`: one back after others
    /// is a later one.
    fn stand_in_on(way: &Arc<WayIn>, node: &NodeId, conn: u64, item: &'static str) -> Arc<std::sync::Mutex<Seen>> {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationRunOutput};
        use pill_proto::wire::{HubFrame, NodeFrame};
        let seen = Arc::new(std::sync::Mutex::new(Seen::default()));
        let files = way.files().unwrap().clone();
        let (line, mut sent) = way.outbox.line();
        way.outbox.put(node, conn, line);
        let features: Vec<String> = pill_proto::wire::WIRE_FEATURES.iter().map(|f| (*f).to_owned()).collect();
        files.note_features(node, &features, false);
        let (node, kept) = (node.clone(), seen.clone());
        tokio::spawn(async move {
            while let Some(out) = sent.recv().await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                let Ok(HubFrame::Integration(order)) = serde_json::from_str::<HubFrame>(&text) else { continue };
                if matches!(&order.op, IntegrationOp::VaultUnlock { credential, .. } if credential.expose() == "slow") {
                    kept.lock().unwrap().ops.push("unlock");
                    let (files, node, kept) = (files.clone(), node.clone(), kept.clone());
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                        kept.lock().unwrap().open = true;
                        files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::VaultUnlocked { expires_in_secs: 60 } }));
                    });
                    continue;
                }
                if matches!(&order.op, IntegrationOp::VaultFetchItem { .. }) {
                    let held = kept.lock().unwrap().slow;
                    kept.lock().unwrap().waited_on |= held;
                    while kept.lock().unwrap().slow {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
                let result = {
                    let mut seen = kept.lock().unwrap();
                    match &order.op {
                        IntegrationOp::VaultUnlock { credential, ttl_secs, .. } => {
                            seen.ops.push("unlock");
                            seen.credentials.push(credential.expose().to_owned());
                            match credential.expose() {
                                "wrong" => IntegrationResult::Refused { reason: "Bitwarden did not unlock: check the master password".into() },
                                _ => {
                                    seen.open = true;
                                    IntegrationResult::VaultUnlocked { expires_in_secs: *ttl_secs }
                                }
                            }
                        }
                        IntegrationOp::VaultFetchItem { .. } => {
                            seen.ops.push("fetch");
                            match item {
                                _ if !std::mem::take(&mut seen.open) => IntegrationResult::Refused { reason: "the vault is locked: unlock it in Inbox first".into() },
                                "" => IntegrationResult::Refused { reason: "that item is not in the vault".into() },
                                item => IntegrationResult::VaultItem { value: SecretString::new(item) },
                            }
                        }
                        IntegrationOp::VaultLock { .. } => {
                            seen.ops.push("lock");
                            seen.open = false;
                            IntegrationResult::VaultLocked
                        }
                        IntegrationOp::Exec { ephemeral_secrets, .. } => {
                            seen.ops.push("exec");
                            seen.ephemeral.extend(ephemeral_secrets.iter().map(|(k, v)| (k.clone(), v.expose().to_owned())));
                            IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(0), stdout: "ok".into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 1, live_view_url: None })
                        }
                        // `bw status` and `bw config server`, the latter refused
                        // while signed in, as `bw` refuses it.
                        IntegrationOp::OwnerStep { run, .. } => {
                            seen.steps.push(run.argv.clone());
                            let (code, stdout) = match run.argv.first().map(String::as_str) {
                                Some("status") => (0, json!({ "serverUrl": seen.server, "status": "locked" }).to_string()),
                                _ => (1, String::new()),
                            };
                            IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(code), stdout, stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 1, live_view_url: None })
                        }
                        _ => IntegrationResult::Refused { reason: "not this test's".into() },
                    }
                };
                files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result }));
            }
        });
        seen
    }

    async fn part_of(way: &WayIn, ask: &AskId) -> PartSpec {
        secret_leases::ask_of(way, ask).await.unwrap().parts[0].spec.clone()
    }

    /// The whole lease (NI-W4): the vault opens with the member's
    /// credential on its machine, a yes reads its one item there and locks
    /// it again at once (the part shown locked, its lease still active),
    /// and the value goes once to its own thread and host; the record never
    /// holds the credential or the value.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_opens_for_one_lease_and_locks_again_once_its_item_is_read() {
        let dir = std::env::temp_dir().join(format!("pill-hub-ni-w4-vault-lease-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let way = hub.way.clone();
        let member = Actor::Member { member: owner.clone() };
        let id_of = |applied: Applied| match applied.output {
            Output::Created { row, .. } => row.id,
            other => panic!("{other:?}"),
        };
        way.send(member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
        let thread = ThreadId::parse(&id_of(way.send(member.clone(), None, "thread.create", json!({ "title": "Deploy", "harness": "a-harness" }), vec![]).await.unwrap())).unwrap();
        let node = NodeId::parse(&id_of(way.send(member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-vault-lease") }), vec![]).await.unwrap())).unwrap();
        way.send(member.clone(), None, "integration.connect", json!({ "integration_id": "bitwarden", "default_node": node }), vec![]).await.unwrap();
        let seen = stand_in(&way, &node, "cf-leased-value-0123456789");
        let agent = Actor::Thread { thread: thread.clone() };
        let part = json!([{ "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "Cloudflare API token#password", "target_host": "api.cloudflare.com", "ttl_secs": 600, "why": "Purge the cache", "env": "CLOUDFLARE_API_TOKEN" }]);
        let raised = way.send(agent.clone(), None, "ask.raise", json!({ "thread": thread, "title": "Lend the Cloudflare token?", "context": "The deploy needs the Cloudflare token for a few minutes to purge the cache; approving lends it to this thread alone.", "blocking": false, "parts": part }), vec![]).await.unwrap();
        let ask = match raised.output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        };

        // No credential: refused, nothing sent.
        assert!(way.send(member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1" }), vec![]).await.is_err());
        assert!(way.send(member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1", "credential": "pw", "ttl_secs": 3_600 }), vec![]).await.is_err(), "at most five minutes");
        assert!(seen.lock().unwrap().ops.is_empty());
        let unlocked = way.send(member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1", "credential": "correct horse battery staple", "ttl_secs": 120 }), vec![]).await.unwrap();
        let Output::SecretLeaseVaultState { vault_state, vault_unlocked_until, .. } = unlocked.output else { panic!("{:?}", unlocked.output) };
        assert_eq!((vault_state, vault_unlocked_until), (VaultLockState::Unlocked, Some(1_900_000_000_000 + 120_000)));
        assert_eq!(seen.lock().unwrap().credentials, vec!["correct horse battery staple".to_owned()]);

        // Yes: its one item read, the vault locked again, the lease active.
        way.send(member.clone(), None, "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
        let lease = match part_of(&way, &ask).await {
            PartSpec::SecretLease { lease_id: Some(lease), .. } => lease,
            other => panic!("{other:?}"),
        };
        let mut sealed = false;
        for _ in 0..200 {
            if way.secret_leases.is_sealed(&lease) && matches!(part_of(&way, &ask).await, PartSpec::SecretLease { vault_state: Some(VaultLockState::Locked), .. }) {
                sealed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(sealed, "its item read and the vault shown locked");
        let PartSpec::SecretLease { vault_state, lease_status, vault_unlocked_until, .. } = part_of(&way, &ask).await else { unreachable!() };
        assert_eq!((vault_state, lease_status, vault_unlocked_until), (Some(VaultLockState::Locked), Some(SecretLeaseStatus::Active), None));
        assert_eq!(way.secret_leases.vault_unlocked_until(&VaultScope::of("bitwarden", None), clock.now()), None, "no unlock left");
        assert_eq!(seen.lock().unwrap().ops, vec!["unlock", "fetch"]);

        // Never in the record.
        let text = serde_json::to_string(&secret_leases::ask_of(&way, &ask).await.unwrap()).unwrap();
        assert!(!text.contains("correct horse") && !text.contains("cf-leased-value"), "{text}");

        // A job of another thread is refused, its own takes it once.
        let other = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let asked = LeaseAsk { ask: ask.clone(), lease_id: lease.clone(), env: None, target_host: Some("api.cloudflare.com".into()) };
        let mut args = json!({ "command": "make purge", "sandbox": {} });
        assert!(stage_job_leases(&way, &other, "call-1", std::slice::from_ref(&asked), &mut args).await.unwrap_err().contains("another thread"));
        let mut args = json!({ "command": "make purge", "sandbox": {} });
        let wrong = LeaseAsk { target_host: Some("evil.example".into()), ..asked.clone() };
        assert!(stage_job_leases(&way, &thread, "call-1", &[wrong], &mut args).await.is_err(), "another host");
        stage_job_leases(&way, &thread, "call-1", std::slice::from_ref(&asked), &mut args).await.unwrap();
        assert_eq!(args["secrets"]["CLOUDFLARE_API_TOKEN"], format!("lease:{lease}"), "a name, never a value");
        assert!(!args.to_string().contains("cf-leased-value"));
        // Held for one job: another command never takes it over, and the very
        // same one, sent again, changes nothing (F7).
        let mut second = json!({ "command": "make other", "sandbox": {} });
        assert!(stage_job_leases(&way, &thread, "call-9", std::slice::from_ref(&asked), &mut second).await.unwrap_err().contains("held for a job"));
        let mut resent = json!({ "command": "make purge", "sandbox": {} });
        stage_job_leases(&way, &thread, "call-1", std::slice::from_ref(&asked), &mut resent).await.unwrap();
        // Named, not spent: a job the record refuses costs no lease.
        let status = |spec: PartSpec| match spec {
            PartSpec::SecretLease { lease_status, .. } => lease_status,
            other => panic!("{other:?}"),
        };
        assert!(way.send(agent.clone(), None, "job.start", json!({ "thread": thread, "command": "  ", "secrets": args["secrets"] }), vec![]).await.is_err(), "an empty command");
        assert_eq!(status(part_of(&way, &ask).await), Some(SecretLeaseStatus::Active), "still the member's to be used");
        // Nor for a job of another thread's.
        let mut elsewhere = json!({ "command": "make purge", "sandbox": {}, "thread": other });
        assert!(stage_job_leases(&way, &thread, "call-1", std::slice::from_ref(&asked), &mut elsewhere).await.unwrap_err().contains("only to a job of the thread"));
        // As the job starts: taken once, for its own thread alone.
        let jobs = way.files().unwrap().jobs().cloned().unwrap();
        let leased = std::collections::BTreeMap::from([("CLOUDFLARE_API_TOKEN".to_owned(), format!("lease:{lease}"))]);
        assert!(jobs.take_staged_leases(&other, "call-1", &leased).await.is_err(), "another thread's job");
        assert!(jobs.take_staged_leases(&thread, "call-2", &leased).await.is_err(), "another command's job");
        let given = jobs.take_staged_leases(&thread, "call-1", &leased).await.unwrap();
        assert_eq!(given, vec![("CLOUDFLARE_API_TOKEN".to_owned(), "cf-leased-value-0123456789".to_owned())]);
        assert_eq!(status(part_of(&way, &ask).await), Some(SecretLeaseStatus::Used));
        assert!(jobs.take_staged_leases(&thread, "call-1", &leased).await.is_err(), "once");
        let mut again = json!({ "command": "make purge", "sandbox": {} });
        assert!(stage_job_leases(&way, &thread, "call-2", &[asked], &mut again).await.unwrap_err().contains("used already"));
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub with OpenBao kept on a stand-in machine and one lease asked,
    /// its vault opened by the member.
    struct Opened {
        hub: crate::Hub,
        way: Arc<WayIn>,
        clock: Arc<crate::ManualClock>,
        member: Actor,
        thread: ThreadId,
        node: NodeId,
        ask: AskId,
        seen: Arc<std::sync::Mutex<Seen>>,
        dir: std::path::PathBuf,
    }

    impl Opened {
        async fn new(name: &str, item: &'static str) -> Opened {
            Opened::with(name, item, false).await
        }

        /// `two`: a second part on the very same vault, its first unlocked.
        async fn with(name: &str, item: &'static str, two: bool) -> Opened {
            let dir = std::env::temp_dir().join(format!("pill-hub-ni-w4-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
            let way = hub.way.clone();
            let member = Actor::Member { member: owner };
            let id_of = |applied: Applied| match applied.output {
                Output::Created { row, .. } => row.id,
                other => panic!("{other:?}"),
            };
            way.send(member.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
            let thread = ThreadId::parse(&id_of(way.send(member.clone(), None, "thread.create", json!({ "title": "Deploy", "harness": "a-harness" }), vec![]).await.unwrap())).unwrap();
            let node = NodeId::parse(&id_of(way.send(member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest(name) }), vec![]).await.unwrap())).unwrap();
            way.send(member.clone(), None, "integration.connect", json!({ "integration_id": "openbao", "default_node": node }), vec![]).await.unwrap();
            let seen = stand_in(&way, &node, item);
            let of = |path: &str, env: &str| json!({ "kind": "secret_lease", "vault_integration": "openbao", "item_name": path, "target_host": "api.example.com", "ttl_secs": 600, "why": "Rotate the key", "env": env });
            let part = if two { json!([of("secret/app#api_key", "API_KEY"), of("secret/other#api_key", "OTHER_KEY")]) } else { json!([of("secret/app#api_key", "API_KEY")]) };
            let raised = way.send(Actor::Thread { thread: thread.clone() }, None, "ask.raise", json!({ "thread": thread, "title": "Lend the app key?", "context": "Rotating the app key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": part }), vec![]).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            let ask = ask.id;
            way.send(member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1", "credential": "s.bao-token-value" }), vec![]).await.unwrap();
            Opened { hub, way, clock, member, thread, node, ask, seen, dir }
        }

        async fn answer(&self, kind: &str) {
            self.answer_part("p1", kind).await.unwrap();
        }

        async fn answer_part(&self, part: &str, kind: &str) -> Result<Applied, Rejected> {
            self.way.send(self.member.clone(), None, "ask.answer", json!({ "ask": self.ask, "part": part, "value": { "kind": kind }, "through": "web" }), vec![]).await
        }

        async fn unlock_part(&self, part: &str, credential: &str) -> Result<Applied, Rejected> {
            self.way.send(self.member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": self.ask, "part": part, "credential": credential }), vec![]).await
        }

        /// A part's vault and lease, as the record shows them.
        async fn shown(&self, part: &str) -> (Option<VaultLockState>, Option<SecretLeaseStatus>) {
            let row = secret_leases::ask_of(&self.way, &self.ask).await.unwrap();
            let PartSpec::SecretLease { vault_state, lease_status, .. } = &row.part(part).unwrap().spec else { panic!() };
            (*vault_state, *lease_status)
        }

        async fn lease_of(&self, part: &str) -> String {
            let row = secret_leases::ask_of(&self.way, &self.ask).await.unwrap();
            let PartSpec::SecretLease { lease_id: Some(lease), .. } = &row.part(part).unwrap().spec else { panic!() };
            lease.clone()
        }

        /// A part's item read and sealed, its vault shown locked again.
        async fn until_sealed(&self, part: &str) {
            for _ in 0..200 {
                let shown = self.shown(part).await;
                assert_ne!(shown.1, Some(SecretLeaseStatus::Revoked), "{part} lost its lease: {:?}", self.ops());
                if shown.0 == Some(VaultLockState::Locked) && self.way.secret_leases.is_sealed(&self.lease_of(part).await) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("{part} was never sealed: {:?}", self.ops());
        }

        /// One lease for `host`, its item read and sealed: the ask it is on
        /// is the one looked at from here on.
        async fn lend(&mut self, host: &str) -> String {
            let part = json!({ "kind": "secret_lease", "vault_integration": "openbao", "item_name": "secret/app#api_key", "target_host": host, "ttl_secs": 600, "why": "Rotate the key", "env": "LEASED_VALUE" });
            let raised = self.way.send(Actor::Thread { thread: self.thread.clone() }, None, "ask.raise", json!({ "thread": self.thread, "title": "Lend the key for one run?", "context": "Rotating the key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": [part] }), vec![]).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            self.ask = ask.id;
            self.unlock_part("p1", "s.bao-token-value").await.unwrap();
            self.answer("yes").await;
            self.until_sealed("p1").await;
            self.lease_of("p1").await
        }

        fn run(&self, call: &Value) -> tokio::task::JoinHandle<Result<Value, String>> {
            let (way, thread, call) = (self.way.clone(), self.thread.clone(), call.clone());
            tokio::spawn(async move { super::super::exec(&way, &thread, &call).await })
        }

        /// [`Self::run`] on a hub started again, whose lease's item is read
        /// anew: held back there until `seen.slow` is off.
        async fn run_waiting(&self, call: &Value) -> tokio::task::JoinHandle<Result<Value, String>> {
            self.way.secret_leases.forget_all();
            {
                let mut seen = self.seen.lock().unwrap();
                (seen.open, seen.slow, seen.waited_on) = (true, true, false);
            }
            let ran = self.run(call);
            for _ in 0..400 {
                if self.seen.lock().unwrap().waited_on {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(self.seen.lock().unwrap().waited_on && !ran.is_finished(), "the run waits for the read");
            ran
        }

        fn ops(&self) -> Vec<&'static str> {
            self.seen.lock().unwrap().ops.clone()
        }

        async fn until_locked_there(&self) {
            for _ in 0..200 {
                if self.seen.lock().unwrap().ops.contains(&"lock") {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("never locked on its machine: {:?}", self.seen.lock().unwrap().ops);
        }

        fn unlocked(&self) -> bool {
            self.way.secret_leases.vault_unlocked_until(&VaultScope::of("openbao", None), self.clock.now()).is_some()
        }

        fn end(self) {
            drop(self.hub);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A profile's sign-in found good, as a check of it keeps it.
    async fn signed_in(way: &WayIn, profile: &IntegrationProfileId) {
        let found = Command::HubIntegrationProfileChecked(IntegrationProfileChecked::found(profile.clone(), ProfileAuthState::Ok, None));
        way.record.hub(way.command_id("integration-checked", profile.as_str()), found).await.unwrap();
    }

    /// A no while the vault is open locks it again at once, on its machine
    /// too, and nothing is read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_no_locks_the_vault_again_and_reads_nothing() {
        let w = Opened::new("vault-no", "unused").await;
        w.answer("no").await;
        w.until_locked_there().await;
        assert!(!w.seen.lock().unwrap().ops.contains(&"fetch"), "nothing read");
        assert!(!w.unlocked());
        w.end();
    }

    /// An ask withdrawn while its vault is open, answered or not, locks it
    /// again at once: never left open for a part nobody can answer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_ask_withdrawn_while_its_vault_is_open_locks_it_again() {
        let w = Opened::new("vault-withdrawn", "unused").await;
        assert!(w.unlocked());
        w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.withdraw", json!({ "ask": w.ask, "note": "done another way" }), vec![]).await.unwrap();
        w.until_locked_there().await;
        assert!(!w.seen.lock().unwrap().ops.contains(&"fetch"), "nothing read");
        assert!(!w.unlocked());
        w.end();
    }

    /// An item its vault does not give ends the lease, revoked, never used:
    /// a run asking for it at once waits for the read, then is refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_item_not_read_ends_the_lease_revoked_never_used() {
        let w = Opened::new("vault-unread", "").await;
        w.answer("yes").await;
        let PartSpec::SecretLease { lease_id: Some(lease), .. } = part_of(&w.way, &w.ask).await else { panic!() };
        let taken = secret_leases::take_for_run(&w.way, &w.ask, &lease, &w.thread, "api.example.com").await;
        assert_eq!(taken.unwrap_err(), LeaseRefusal::Revoked);
        let mut status = None;
        for _ in 0..200 {
            let PartSpec::SecretLease { lease_status, .. } = part_of(&w.way, &w.ask).await else { panic!() };
            status = lease_status;
            if status == Some(SecretLeaseStatus::Revoked) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(status, Some(SecretLeaseStatus::Revoked));
        assert_eq!(w.ops().iter().filter(|op| **op == "fetch").count(), 1, "read once");
        assert!(!w.unlocked());
        w.end();
    }

    /// A run asking for its lease the moment it is approved waits for the
    /// read in flight and is given the value, read once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_run_racing_the_read_is_given_the_value_read_once() {
        let w = Opened::new("vault-race", "bao-leased-value-0123").await;
        w.answer("yes").await;
        let PartSpec::SecretLease { lease_id: Some(lease), .. } = part_of(&w.way, &w.ask).await else { panic!() };
        let taken = secret_leases::take_for_run(&w.way, &w.ask, &lease, &w.thread, "api.example.com").await.unwrap().expect("sealed");
        assert_eq!(taken.expose(), b"bao-leased-value-0123");
        assert_eq!(w.seen.lock().unwrap().ops.iter().filter(|op| **op == "fetch").count(), 1);
        w.end();
    }

    /// A credential its vault refuses is said in the vault's own words, as
    /// the member's to put right, never as a fault of the hub's store; the
    /// vault stays shown locked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_wrong_credential_is_said_plainly_and_leaves_the_vault_locked() {
        let w = Opened::new("vault-wrong", "unused").await;
        w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.ask, "part": "p1" }), vec![]).await.unwrap();
        let refused = w.way.send(w.member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": w.ask, "part": "p1", "credential": "wrong" }), vec![]).await.unwrap_err();
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason == "Bitwarden did not unlock: check the master password"), "{refused:?}");
        assert!(!refused.to_string().contains("store failed"), "{refused}");
        let PartSpec::SecretLease { vault_state, .. } = part_of(&w.way, &w.ask).await else { panic!() };
        assert_eq!(vault_state, Some(VaultLockState::Locked));
        assert!(!w.unlocked());
        w.end();
    }

    /// A lock the record does not take is refused, never said done, and the
    /// vault is locked on its machine and dropped here all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lock_the_record_does_not_take_still_locks_the_machine() {
        let w = Opened::new("vault-unwritten", "unused").await;
        let lock = || w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.ask, "part": "p1" }), vec![]);
        w.hub.record.freeze(true).await;
        let refused = lock().await.unwrap_err();
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
        assert_eq!(w.ops(), vec!["unlock", "lock"]);
        assert!(!w.unlocked());
        w.hub.record.freeze(false).await;
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Unlocked), "the premise: not written");
        lock().await.expect("locked");
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Locked));
        w.end();
    }

    /// Locked after a lease's time ran out, before the sweep reached it: it
    /// expired, and no lease is counted revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lapsed_lease_is_expired_by_a_lock_never_revoked() {
        let w = Opened::new("vault-lapsed", "bao-leased-value-0123").await;
        w.answer("yes").await;
        for _ in 0..200 {
            if matches!(part_of(&w.way, &w.ask).await, PartSpec::SecretLease { vault_state: Some(VaultLockState::Locked), lease_status: Some(SecretLeaseStatus::Active), .. }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        w.clock.advance(601_000);
        let locked = w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.ask, "part": "p1" }), vec![]).await.unwrap();
        let Output::SecretLeaseVaultState { revoked, .. } = locked.output else { panic!("{:?}", locked.output) };
        assert_eq!(revoked, 0);
        let PartSpec::SecretLease { lease_status, .. } = part_of(&w.way, &w.ask).await else { panic!() };
        assert_eq!(lease_status, Some(SecretLeaseStatus::Expired));
        w.end();
    }

    /// F1: one unlock is one part's. Two parts of one vault, both answered
    /// yes, each read under its own unlock, as the machine's session is
    /// spent by one read: neither lease is lost to the other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn two_yeses_on_one_vault_are_each_read_under_their_own_unlock() {
        let w = Opened::with("vault-yes-yes", "bao-leased-value-0123", true).await;
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Unlocked));
        assert_eq!(w.shown("p2").await.0, Some(VaultLockState::Locked), "the other part is never shown unlocked by it");
        assert!(w.answer_part("p2", "yes").await.is_err(), "a yes with its vault locked lends nothing");
        w.answer("yes").await;
        // At once, while the first may still be read: it waits for that read.
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        w.answer_part("p2", "yes").await.unwrap();
        w.until_sealed("p1").await;
        w.until_sealed("p2").await;
        assert_eq!(w.ops(), vec!["unlock", "fetch", "unlock", "fetch"]);
        assert_eq!((w.shown("p1").await.1, w.shown("p2").await.1), (Some(SecretLeaseStatus::Active), Some(SecretLeaseStatus::Active)));
        w.end();
    }

    /// An approval (`p1`), then an optional lease on the same vault (`p2`)
    /// asked on its yes, as [`Opened`]'s own ask now, `p1` answered so.
    async fn then_lease(w: &mut Opened, first: Option<&str>) -> AskId {
        let parts = json!([
            { "id": "p1", "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" },
            { "id": "p2", "kind": "secret_lease", "vault_integration": "openbao", "item_name": "secret/late#api_key", "target_host": "api.example.com", "ttl_secs": 600, "why": "Rotate the key", "env": "LATE_KEY", "required": false, "when": { "equals": { "part": "p1", "value": "yes" } } },
        ]);
        let raised = w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.raise", json!({ "thread": w.thread, "title": "Go ahead, and lend the key?", "context": "Rotating the app key may need it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": parts }), vec![]).await.unwrap();
        let Output::Raised { ask } = raised.output else { panic!() };
        let before = std::mem::replace(&mut w.ask, ask.id);
        if let Some(first) = first {
            w.answer(first).await;
            assert_eq!(secret_leases::ask_of(&w.way, &w.ask).await.unwrap().state, AskState::Answered);
        }
        before
    }

    /// `#59866`: a lease an answered ask still asks opens its vault for that
    /// part alone, its late yes read and the vault locked again, as on an
    /// open ask. One it does not ask opens nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_answered_asks_waiting_lease_opens_its_vault_and_is_read() {
        let mut w = Opened::new("vault-late-yes", "bao-leased-value-0123").await;
        let first = then_lease(&mut w, Some("yes")).await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        assert_eq!(w.shown("p2").await.0, Some(VaultLockState::Unlocked));
        let row = secret_leases::ask_of(&w.way, &first).await.unwrap();
        assert!(matches!(&row.part("p1").unwrap().spec, PartSpec::SecretLease { vault_state: Some(VaultLockState::Locked), .. }), "the part it was open for before is shown locked");
        w.answer_part("p2", "yes").await.unwrap();
        w.until_sealed("p2").await;
        assert_eq!(w.ops(), vec!["unlock", "unlock", "fetch"]);
        assert!(!w.unlocked(), "locked again once read");
        then_lease(&mut w, Some("no")).await;
        assert!(w.unlock_part("p2", "s.bao-token-value").await.is_err(), "not asked");
        assert_eq!(w.ops().len(), 3, "no credential sent for it");
        w.end();
    }

    /// `#59866`: a vault opened anew for another part is shown locked on an
    /// answered ask's waiting lease too: its late yes never lends a lease
    /// whose item the new session cannot read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_opened_anew_takes_back_an_answered_asks_unlock() {
        let mut w = Opened::new("vault-late-moved", "bao-leased-value-0123").await;
        let first = then_lease(&mut w, Some("yes")).await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        let late = std::mem::replace(&mut w.ask, first);
        w.unlock_part("p1", "s.bao-token-value").await.unwrap();
        let open = std::mem::replace(&mut w.ask, late);
        assert_eq!(w.shown("p2").await.0, Some(VaultLockState::Locked));
        assert!(w.answer_part("p2", "yes").await.is_err(), "locked: no lease");
        w.ask = open;
        w.answer("yes").await;
        w.until_sealed("p1").await;
        assert_eq!(w.ops(), vec!["unlock", "unlock", "unlock", "fetch"]);
        w.end();
    }

    /// `#61394`: the member's answers come one at a time, a required one
    /// first, which answers the ask: a lease behind an optional question
    /// after it keeps its vault open until that one is answered too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_stays_open_while_a_question_before_its_lease_is_still_asked() {
        for (how, lends) in [("key", true), ("skip", false)] {
            let mut w = Opened::new(&format!("vault-chain-{how}"), "bao-leased-value-0123").await;
            let parts = json!([
                { "id": "p1", "kind": "approve", "action": "Go ahead", "does": "Starts it", "where": "Here", "undo": "Stop it" },
                { "id": "p2", "kind": "choice", "question": "How does it sign in?", "required": false, "options": [{ "id": "key", "label": "With the key", "consequence": "The key is lent." }, { "id": "skip", "label": "Skip it", "consequence": "Nothing is lent." }], "when": { "equals": { "part": "p1", "value": "yes" } } },
                { "id": "p3", "kind": "secret_lease", "vault_integration": "openbao", "item_name": "secret/late#api_key", "target_host": "api.example.com", "ttl_secs": 600, "why": "Rotate the key", "env": "LATE_KEY", "required": false, "when": { "selected": { "part": "p2", "option": "key" } } },
            ]);
            let raised = w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.raise", json!({ "thread": w.thread, "title": "Go ahead, and how?", "context": "Rotating the app key may need it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": parts }), vec![]).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            w.ask = ask.id;
            // Both picked and the vault opened, then sent one by one.
            w.unlock_part("p3", "s.bao-token-value").await.unwrap();
            w.answer("yes").await;
            fulfil(&w.way, &w.ask).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            let row = secret_leases::ask_of(&w.way, &w.ask).await.unwrap();
            assert!(row.state == AskState::Answered && !row.part_is_active("p3"), "answered, its lease not asked yet");
            assert_eq!(w.shown("p3").await.0, Some(VaultLockState::Unlocked), "{how}");
            assert!(w.unlocked());
            w.way.send(w.member.clone(), None, "ask.answer", json!({ "ask": w.ask, "part": "p2", "value": { "kind": "chosen", "options": [how] }, "through": "web" }), vec![]).await.unwrap();
            if lends {
                w.answer_part("p3", "yes").await.expect("its vault still open");
                w.until_sealed("p3").await;
                assert_eq!(w.ops(), vec!["unlock", "unlock", "fetch"]);
            } else {
                // Asked by nothing any more: locked at once.
                w.until_locked_there().await;
                assert_eq!(w.shown("p3").await.0, Some(VaultLockState::Locked));
            }
            assert!(!w.unlocked(), "{how}");
            w.end();
        }
    }

    /// A vault opened ahead of the step that asks for it is locked again, on
    /// its machine too, once the answer given asks for no lease.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_open_for_a_part_no_longer_asked_locks_again() {
        let mut w = Opened::new("vault-unasked", "bao-leased-value-0123").await;
        then_lease(&mut w, None).await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        w.answer("no").await;
        w.until_locked_there().await;
        assert_eq!(w.shown("p2").await.0, Some(VaultLockState::Locked));
        assert!(!w.unlocked());
        assert_eq!(w.ops(), vec!["unlock", "unlock", "lock"]);
        w.end();
    }

    /// F1: a yes this hub has not heard of yet (kept, its listener not run)
    /// is read before the vault is opened for another part, or checked with a
    /// token: the session that would read it is never thrown away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_yes_not_heard_of_yet_is_read_before_the_vault_opens_anew() {
        let w = Opened::with("vault-yes-unheard", "bao-leased-value-0123", true).await;
        w.answer("yes").await;
        w.until_sealed("p1").await;
        // As it stood before the yes was heard: nothing known here of the
        // lease, its vault still open on its machine.
        let unheard = || {
            w.way.secret_leases.forget_all();
            w.seen.lock().unwrap().open = true;
        };
        unheard();
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        assert_eq!(w.ops(), vec!["unlock", "fetch", "fetch", "unlock"], "the first's item, then the second's unlock");
        assert!(w.way.secret_leases.is_sealed(&w.lease_of("p1").await));
        assert_eq!((w.shown("p1").await.1, w.shown("p2").await.0), (Some(SecretLeaseStatus::Active), Some(VaultLockState::Unlocked)));
        unheard();
        let entry = catalog().get("openbao").unwrap().clone();
        verify_token(&w.way, &entry, None, &Planned::Unconnected, &w.node, SecretString::new("s.other-token")).await.unwrap();
        assert!(w.way.secret_leases.is_sealed(&w.lease_of("p1").await), "nor by a token checked in Settings");
        assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Active));
        w.end();
    }

    /// F1: no on one part, then its vault unlocked for another and answered
    /// yes: the old no never locks what is open now, or being read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_earlier_no_never_locks_the_vault_a_later_yes_reads() {
        let w = Opened::with("vault-no-yes", "bao-leased-value-0123", true).await;
        w.answer("no").await;
        w.until_locked_there().await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        w.answer_part("p2", "yes").await.unwrap();
        w.until_sealed("p2").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(w.ops(), vec!["unlock", "lock", "unlock", "fetch"]);
        w.end();
        // Unlocked for the second while the first was open: that one is shown
        // locked, and a no on it now touches nothing.
        let w = Opened::with("vault-no-moved", "bao-leased-value-0123", true).await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        assert_eq!((w.shown("p1").await.0, w.shown("p2").await.0), (Some(VaultLockState::Locked), Some(VaultLockState::Unlocked)));
        w.answer("no").await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(w.unlocked(), "still open for the second");
        w.answer_part("p2", "yes").await.unwrap();
        w.until_sealed("p2").await;
        assert_eq!(w.ops(), vec!["unlock", "unlock", "fetch"], "never locked under it");
        w.end();
    }

    /// `itm_01MAV3NFW57EHHTM8DWCGA0K3D`: an unlock, a read and a lock of
    /// OpenBao's all run in the profile's own `HOME`, never the person's,
    /// where `bao` would find their `~/.vault-token`: a machine too old to
    /// move it is sent none of them.
    #[test]
    fn openbaos_vault_runs_ask_for_the_profiles_own_home() {
        let entry = catalog().get("openbao").unwrap().clone();
        let node = NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap();
        let run = vault_run(&VaultHost { kind: VaultKind::OpenBao, entry, profile: None, node, planned: Planned::Unconnected }).unwrap();
        assert!(run.isolate_home, "{run:?}");
        for op in [
            IntegrationOp::VaultUnlock { run: run.clone(), vault_kind: VaultKind::OpenBao, credential: SecretString::new("s.token"), ttl_secs: 1, server: None },
            IntegrationOp::VaultFetchItem { run: run.clone(), vault_kind: VaultKind::OpenBao, item_name: "secret/app".into(), item_ref: None },
            IntegrationOp::VaultLock { run: run.clone(), vault_kind: VaultKind::OpenBao },
        ] {
            assert!(crate::files::isolate_home_gate(&op, false, "Studio").unwrap_err().contains("update Pill on that machine"));
            assert!(crate::files::isolate_home_gate(&op, true, "Studio").is_ok());
        }
    }

    /// F5: locked by the owner while its machine was still opening it: never
    /// shown open after, and locked there again once it did open.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_locked_while_it_opens_is_never_left_open() {
        let w = Opened::new("vault-lock-race", "unused").await;
        let opening = {
            let (way, member, ask) = (w.way.clone(), w.member.clone(), w.ask.clone());
            tokio::spawn(async move { way.send(member, None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1", "credential": "slow" }), vec![]).await })
        };
        for _ in 0..200 {
            if w.ops().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.ask, "part": "p1" }), vec![]).await.unwrap();
        assert!(opening.await.unwrap().unwrap_err().to_string().contains("locked while it opened"));
        assert!(!w.unlocked());
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Locked));
        for _ in 0..200 {
            if w.ops().len() == 4 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(w.ops(), vec!["unlock", "unlock", "lock", "lock"], "the owner's, then once it had opened");
        assert!(!w.seen.lock().unwrap().open);
        w.end();
    }

    /// F5: an unlock its machine refused, and a read it refused, each have it
    /// told to lock: nothing stays open there that the hub knows nothing of.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_unlock_or_a_read_that_fails_locks_the_vault_there() {
        let w = Opened::new("vault-fails", "").await;
        assert!(w.unlock_part("p1", "wrong").await.is_err());
        w.until_locked_there().await;
        w.unlock_part("p1", "s.bao-token-value").await.unwrap();
        w.answer("yes").await;
        for _ in 0..200 {
            if w.ops().len() == 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(w.ops(), vec!["unlock", "unlock", "lock", "unlock", "fetch", "lock"]);
        w.end();
    }

    /// F5: a hub started again remembers no unlock: a no, or a withdrawal,
    /// still locks the vault its record shows open.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_no_after_the_hub_started_again_still_locks_the_vault() {
        let w = Opened::new("vault-restarted-no", "unused").await;
        w.way.secret_leases.forget_all();
        assert!(!w.unlocked());
        w.answer("no").await;
        w.until_locked_there().await;
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Locked));
        w.end();
        let w = Opened::new("vault-restarted-withdrawn", "unused").await;
        w.way.secret_leases.forget_all();
        w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.withdraw", json!({ "ask": w.ask, "note": "done another way" }), vec![]).await.unwrap();
        w.until_locked_there().await;
        w.end();
    }

    /// F5: a token checked in Settings has the machine's one session of that
    /// profile: an unlock open in Inbox is shown locked, never left shown
    /// open with nothing behind it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_token_checked_in_settings_never_leaves_an_unlock_shown_open() {
        let w = Opened::new("vault-verify", "unused").await;
        let entry = catalog().get("openbao").unwrap().clone();
        verify_token(&w.way, &entry, None, &Planned::Unconnected, &w.node, SecretString::new("s.other-token")).await.unwrap();
        assert!(!w.unlocked());
        assert_eq!(w.shown("p1").await.0, Some(VaultLockState::Locked));
        w.until_locked_there().await;
        assert!(w.answer_part("p1", "yes").await.is_err(), "unlocked again first");
        w.end();
    }

    /// `#64596` P2-2: a profile removed while an unlock, or a read, of its
    /// vault waits its turn is sent neither, whether the lease names it or
    /// it is the vault's one profile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_profile_removed_while_its_vault_waits_its_turn_is_sent_nothing() {
        for (named, reads) in [(false, false), (true, false), (false, true), (true, true)] {
            let w = Opened::new(&format!("vault-removed-{named}-{reads}"), "bao-leased-value-0123").await;
            w.way.send(w.member.clone(), None, "integration.profile_add", json!({ "integration_id": "openbao", "name": "Work", "fields": { "address": "https://bao.example.com" } }), vec![]).await.unwrap();
            let profile = w.way.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|p| p.integration_id == "openbao").unwrap().id;
            let mut part = json!({ "kind": "secret_lease", "vault_integration": "openbao", "item_name": "secret/late#api_key", "target_host": "api.example.com", "ttl_secs": 600, "why": "Rotate the key", "env": "LATE_KEY" });
            if named {
                part["vault_profile_id"] = json!(profile);
            }
            let raised = w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.raise", json!({ "thread": w.thread, "title": "Lend the late key?", "context": "Rotating the late key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": [part] }), vec![]).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            let unlock = {
                let (way, member, ask) = (w.way.clone(), w.member.clone(), ask.id.clone());
                async move { way.send(member, None, "integration.secret_lease_unlock", json!({ "ask": ask, "part": "p1", "credential": "s.late-token" }), vec![]).await }
            };
            let status = async || match part_of(&w.way, &ask.id).await {
                PartSpec::SecretLease { lease_status, .. } => lease_status,
                other => panic!("{other:?}"),
            };
            let turn = w.way.secret_leases.turn(&VaultScope::of("openbao", Some(&profile)));
            // Removed only once the unlock, or the read, waits for the turn
            // `held` holds: it has found the profile by then. The registry
            // and `held` have the turn too.
            let remove = async |held: &tokio::sync::OwnedMutexGuard<()>| {
                for _ in 0..400 {
                    if Arc::strong_count(tokio::sync::OwnedMutexGuard::mutex(held)) > 2 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                assert!(Arc::strong_count(tokio::sync::OwnedMutexGuard::mutex(held)) > 2, "named {named}: it never waited its turn");
                w.way.send(w.member.clone(), None, "integration.profile_remove", json!({ "profile": profile }), vec![]).await.unwrap();
            };
            if reads {
                unlock.await.unwrap();
                let held = turn.lock_owned().await;
                w.way.send(w.member.clone(), None, "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
                remove(&held).await;
                assert!(!w.ops().contains(&"fetch"), "named {named}: it waits its turn");
                drop(held);
                for _ in 0..200 {
                    if status().await == Some(SecretLeaseStatus::Revoked) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                assert_eq!(status().await, Some(SecretLeaseStatus::Revoked), "named {named}");
                assert!(!w.ops().contains(&"fetch"), "named {named}: {:?}", w.ops());
            } else {
                let held = turn.lock_owned().await;
                let opening = tokio::spawn(unlock);
                remove(&held).await;
                assert!(!opening.is_finished(), "named {named}: it waits its turn");
                drop(held);
                let refused = opening.await.unwrap().unwrap_err().to_string();
                assert!(refused.contains("removed or moved") || refused.contains("no such profile"), "named {named}: {refused}");
                assert!(!w.seen.lock().unwrap().credentials.contains(&"s.late-token".to_owned()), "named {named}: its credential was never sent");
            }
            w.end();
        }
    }

    /// F9: a machine unpaired since is never sent a credential.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_revoked_machine_is_never_sent_a_credential() {
        let w = Opened::new("vault-revoked", "unused").await;
        let (sent, credentials) = (w.ops().len(), w.seen.lock().unwrap().credentials.len());
        w.way.send(w.member.clone(), None, "node.revoke", json!({ "node": w.node }), vec![]).await.unwrap();
        let refused = w.unlock_part("p1", "s.bao-token-value").await.unwrap_err();
        assert!(refused.to_string().contains("no longer paired"), "{refused}");
        assert_eq!((w.ops().len(), w.seen.lock().unwrap().credentials.len()), (sent, credentials));
        w.end();
    }

    /// F9: a Bitwarden profile signing in again on its own server: one set
    /// already is never set again, which `bw` refuses while signed in; another
    /// is set, and its refusal said.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_set_already_is_never_set_again_at_sign_in() {
        let w = Opened::new("vault-server", "unused").await;
        w.way.send(w.member.clone(), None, "integration.connect", json!({ "integration_id": "bitwarden", "default_node": w.node }), vec![]).await.unwrap();
        w.way.send(w.member.clone(), None, "integration.profile_add", json!({ "integration_id": "bitwarden", "name": "Work", "fields": { "server": "https://vault.example.eu", "client_id": "user.0f0e0d0c" } }), vec![]).await.unwrap();
        let row = w.way.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|p| p.integration_id == "bitwarden").unwrap();
        let entry = catalog().get("bitwarden").unwrap().clone();
        let first = || bitwarden_server_first(&w.way, &w.member, &entry, Some(&row), &w.node);
        w.seen.lock().unwrap().server = "https://Vault.example.eu/".into();
        first().await.unwrap();
        assert_eq!(w.seen.lock().unwrap().steps, vec![vec!["status".to_owned()]], "asked, never set");
        w.seen.lock().unwrap().server = "https://vault.bitwarden.com".into();
        assert!(first().await.unwrap_err().contains("sign this profile out"));
        assert_eq!(w.seen.lock().unwrap().steps.last().unwrap(), &["config", "server", "https://vault.example.eu"]);
        w.end();
    }

    /// F9: a cloud sandbox's link keeps no vault, whatever it says it does:
    /// nothing leased, nor a credential, is sent to it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_cloud_sandboxs_link_never_opens_a_vault() {
        let w = Opened::new("vault-sandbox-link", "unused").await;
        let files = w.way.files().unwrap();
        assert!(files.opens_vault_leases(&w.node));
        let features: Vec<String> = pill_proto::wire::WIRE_FEATURES.iter().map(|f| (*f).to_owned()).collect();
        files.note_features(&w.node, &features, true);
        assert!(!files.opens_vault_leases(&w.node));
        assert!(w.unlock_part("p1", "s.bao-token-value").await.is_err());
        assert_eq!(w.seen.lock().unwrap().credentials.len(), 1, "the first unlock's alone");
        w.end();
    }

    /// F2: a lease the member lent to one integration is never a job's; a
    /// `sandbox` that is no object is no sandbox.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_for_an_integration_is_never_given_to_a_job() {
        let w = Opened::new("vault-target", "bao-leased-value-0123").await;
        let part = json!([{ "kind": "secret_lease", "vault_integration": "openbao", "item_name": "secret/cf#token", "target_host": "api.cloudflare.com", "target_integration": "cloudflare", "ttl_secs": 600, "why": "Purge the cache", "env": "LEASED_VALUE" }]);
        let raised = w.way.send(Actor::Thread { thread: w.thread.clone() }, None, "ask.raise", json!({ "thread": w.thread, "title": "Lend the Cloudflare token?", "context": "Purging the cache needs the token for a minute; approving lends it to Cloudflare alone.", "blocking": false, "parts": part }), vec![]).await.unwrap();
        let Output::Raised { ask } = raised.output else { panic!() };
        w.way.send(w.member.clone(), None, "integration.secret_lease_unlock", json!({ "ask": ask.id, "part": "p1", "credential": "s.bao-token-value" }), vec![]).await.unwrap();
        w.way.send(w.member.clone(), None, "ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
        let PartSpec::SecretLease { lease_id: Some(lease_id), .. } = part_of(&w.way, &ask.id).await else { panic!() };
        let asked = LeaseAsk { ask: ask.id.clone(), lease_id: lease_id.clone(), env: None, target_host: Some("api.cloudflare.com".into()) };
        let mut args = json!({ "command": "make purge", "sandbox": {} });
        let why = stage_job_leases(&w.way, &w.thread, "call-1", std::slice::from_ref(&asked), &mut args).await.unwrap_err();
        assert!(why.contains("cloudflare alone"), "{why}");
        assert!(args.get("secrets").is_none_or(|s| s.as_object().is_none_or(|s| s.is_empty())), "{args}");
        assert_eq!(way_status(&w.way, &ask.id).await, Some(SecretLeaseStatus::Active), "and nothing spent");
        // Nor is a `sandbox: true` one: held to its machine as any other.
        for loose in [json!(true), json!("yes"), json!(1)] {
            let mut args = json!({ "command": "make purge", "sandbox": loose });
            let why = stage_job_leases(&w.way, &w.thread, "call-1", std::slice::from_ref(&asked), &mut args).await.unwrap_err();
            assert!(why.contains("isn't on a machine yet"), "{why}");
        }
        w.end();
    }

    async fn way_status(way: &WayIn, ask: &AskId) -> Option<SecretLeaseStatus> {
        let PartSpec::SecretLease { lease_status, .. } = part_of(way, ask).await else { panic!() };
        lease_status
    }

    /// F7: the hub's own name for a lease is refused among a job's secrets,
    /// leases given beside it or not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_is_never_named_among_a_jobs_secrets() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("named", &thread, &["app-key-value-0"]).await;
        for name in [format!("lease:{}", w.leases[0].lease_id), "LEASE:x".into(), " lease:x".into()] {
            let mut args = json!({ "command": "env", "sandbox": {}, "secrets": { "OTHER": name } });
            assert!(no_lease_among_secrets(&args).unwrap_err().contains("secret_leases"));
            assert!(stage_job_leases(&w.way, &thread, "call-1", &[], &mut args).await.is_err(), "with no lease given");
            assert!(stage_job_leases(&w.way, &thread, "call-1", &w.leases, &mut args).await.is_err(), "nor beside one");
        }
        assert!(no_lease_among_secrets(&json!({ "secrets": { "GH_TOKEN": "github-token" } })).is_ok());
        // Held, then ended by the owner: held for no job any more.
        let jobs = w.way.files().unwrap().jobs().cloned().unwrap();
        let mut args = json!({ "command": "env", "sandbox": {} });
        stage_job_leases(&w.way, &thread, "call-1", &w.leases, &mut args).await.unwrap();
        w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.leases[0].ask, "part": "p1" }), vec![]).await.unwrap();
        assert!(jobs.take_staged_leases(&thread, "call-1", &w.secrets()).await.unwrap_err().contains("no longer held"));
        w.end();
    }

    /// One variable given twice is refused, a kept secret's in any case (a
    /// lease's own is in capitals alone), and nothing is held for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_jobs_lease_is_given_no_variable_twice_in_any_case() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::given_as("twice", &thread, &["GH_TOKEN", "GH_TOKEN", "OTHER_TOKEN", ""]).await;
        // Beside a kept secret.
        for kept in ["GH_TOKEN", "gh_token", "Gh_Token"] {
            let mut args = json!({ "command": "env", "sandbox": {}, "secrets": { kept: "github-token" } });
            let why = stage_job_leases(&w.way, &thread, "call-1", &w.leases[..1], &mut args).await.unwrap_err();
            assert_eq!(why, "`GH_TOKEN` is given twice", "{kept}");
            assert_eq!(args["secrets"], json!({ kept: "github-token" }), "no lease named");
        }
        // Beside another lease.
        let why = stage_job_leases(&w.way, &thread, "call-1", &w.leases[..2], &mut json!({ "command": "env", "sandbox": {} })).await.unwrap_err();
        assert_eq!(why, "`GH_TOKEN` is given twice");
        // One in small letters is no lease's, whatever is beside it: a card
        // naming one is never raised, nor does a job name one of its own.
        let small = LeaseAsk { env: Some("gh_token".into()), ..w.leases[3].clone() };
        let why = stage_job_leases(&w.way, &thread, "call-1", &[small], &mut json!({ "command": "env", "sandbox": {} })).await.unwrap_err();
        assert!(why.contains("not a variable a leased value may be given as"), "{why}");
        // Nor one the record refuses any job (`job_lease_env_reserved`).
        for reserved in ["PATH", "PILL_FOO", "PYTHON_TOKEN", "GIT_PAGER"] {
            let named = LeaseAsk { env: Some(reserved.into()), ..w.leases[3].clone() };
            let why = stage_job_leases(&w.way, &thread, "call-1", &[named], &mut json!({ "command": "env", "sandbox": {} })).await.unwrap_err();
            assert!(why.contains("not a variable a leased value may be given as"), "{reserved}: {why}");
        }
        // None was held by those: another command takes them, under names
        // that differ by more than their case.
        let mut args = json!({ "command": "env", "sandbox": {}, "secrets": { "gh_token_2": "github-token" } });
        let apart = [w.leases[0].clone(), w.leases[2].clone()];
        stage_job_leases(&w.way, &thread, "call-2", &apart, &mut args).await.unwrap();
        assert_eq!(args["secrets"].as_object().unwrap().len(), 3, "{args}");
        w.end();
    }

    /// F7: a `job_start` its thread may not call, or the record refuses,
    /// holds no lease: the next one that names it is taken as the first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_start_refused_holds_no_lease() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("refused-start", &thread, &["app-key-value-0"]).await;
        let lease = &w.leases[0];
        let start = async |call: &str, over: Value| {
            let mut args = json!({ "thread": thread, "command": "env", "sandbox": { "upload": false }, "secret_leases": [{ "ask": lease.ask, "lease_id": lease.lease_id, "target_host": "api.example.com" }] });
            args.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
            w.hub.tools.run_for_socket(&thread, false, "job.start", args, call.into()).await.1.unwrap_or_default()
        };
        let staged = || w.way.files().unwrap().jobs().unwrap().holds_lease(&lease.lease_id);
        let integration = ConnectionId::parse("con_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let why = start("c1", json!({ "secrets": { "OTHER": integration } })).await;
        assert!(!why.is_empty() && !staged(), "an integration it is not offered: {why}");
        let why = start("c2", json!({ "command": "  " })).await;
        assert!(why.contains("empty") && !staged(), "{why}");
        let why = start("c3", json!({ "secrets": { "OTHER": format!("lease:{}", lease.lease_id) } })).await;
        assert!(why.contains("secret_leases") && !staged(), "{why}");
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)]);
        w.end();
    }

    #[cfg(unix)]
    impl Lent {
        /// A `job_start` of its thread with its first lease, as the call
        /// `call`: what the thread is answered, else why not.
        async fn start(&self, call: &str, over: Value) -> Result<Value, String> {
            let mut args = json!({ "thread": self.thread, "command": "env", "sandbox": { "upload": false }, "secret_leases": [{ "ask": self.leases[0].ask, "lease_id": self.leases[0].lease_id, "target_host": "api.example.com" }] });
            args.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
            let (said, refused) = self.hub.tools.run_for_socket(&self.thread, false, "job.start", args, call.into()).await;
            match refused {
                Some(why) => Err(why),
                None => Ok(serde_json::from_str(&said).unwrap()),
            }
        }

        /// A sandbox provider for its jobs, whose program makes none: a job
        /// that starts spends nothing.
        async fn provider(&self) {
            use std::os::unix::fs::PermissionsExt;
            let plugin = self.dir.join("pill-sandbox-none");
            std::fs::write(&plugin, "#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{\"api\":1,\"name\":\"None\",\"fields\":{}}' ;;\n*) echo '{\"error\":{\"code\":\"boom\",\"message\":\"no sandbox today\"}}'; exit 2 ;;\nesac\n").unwrap();
            std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
            self.way.send(self.member.clone(), None, "sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "None", "fields": {}, "use_for_heavy_jobs": true }), vec![]).await.unwrap();
        }

        fn holds(&self) -> bool {
            self.way.files().unwrap().jobs().unwrap().holds_lease(&self.leases[0].lease_id)
        }

        async fn until_let_go(&self) {
            for _ in 0..200 {
                if !self.holds() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("still held");
        }
    }

    /// `#55933` Minor 3: a `job_start` sent again under its idempotency key
    /// is given back what the first was, its lease held for that one or
    /// spent already; the same key for another job is refused, and lets go
    /// of nothing.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_start_sent_again_is_given_back_its_first_answer() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("sent-again", &thread, &["app-key-value-0"]).await;
        w.provider().await;
        // One that keeps its sandbox is asked of the member, its lease held.
        let args = json!({ "sandbox": { "upload": false, "keep": true }, "idempotency_key": "deploy-1" });
        let first = w.start("c0", args.clone()).await.unwrap();
        assert!(first["output"]["kind"] == "raised" && first["replayed"].is_null(), "{first}");
        assert!(w.holds(), "held for the job it asks for");
        let again = w.start("c1", args.clone()).await.unwrap();
        assert!(again["output"]["ask"]["id"] == first["output"]["ask"]["id"] && again["replayed"] == true, "asked once: {again}");
        // Another job under the same key: refused, the first's lease kept.
        let why = w.start("c2", json!({ "command": "env | sort", "sandbox": args["sandbox"], "idempotency_key": "deploy-1" })).await.unwrap_err();
        assert!(!why.is_empty() && w.holds(), "{why}");
        // Spent since: still the first answer, never "used already".
        w.way.secret_leases.settle(w.way.secret_leases.binding(&w.leases[0].lease_id).unwrap(), SecretLeaseStatus::Used);
        let again = w.start("c3", args.clone()).await.unwrap();
        assert!(again["output"]["ask"]["id"] == first["output"]["ask"]["id"] && again["replayed"] == true, "{again}");
        // Under a key of its own it is a new job, which needs a live lease.
        let why = w.start("c4", json!({ "sandbox": args["sandbox"], "idempotency_key": "deploy-2" })).await.unwrap_err();
        assert!(why.contains("secret lease"), "{why}");
        w.end();
    }

    /// `if_allowed`: a `job_start` that would be asked of the member is
    /// refused, nobody asked, and its lease is let go unspent for another
    /// job to name; on a machine (a command given secrets is asked every
    /// time) as in a sandbox. Its refusal is no wrong argument's.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_start_only_if_allowed_asks_nobody_and_lets_its_lease_go() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("if-allowed", &thread, &["app-key-value-0"]).await;
        w.provider().await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("if-allowed") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let _seen = stand_in(&w.way, &node, "unused");
        let rows = async || w.way.record.read(|store| Ok((store.all::<Ask>()?.len(), store.all::<pill_proto::Job>()?.len()))).await.unwrap();
        let before = rows().await;

        let on_machine = json!({ "sandbox": null, "node": node });
        let kept = json!({ "sandbox": { "upload": false, "keep": true } });
        for (call, over, held_by) in [("c1", &on_machine, "this command is given secrets, so each run requires approval"), ("c2", &kept, "keeping a sandbox without a bounded ttl_s requires approval")] {
            let mut only = over.clone();
            only["if_allowed"] = json!(true);
            let why = w.start(call, only).await.unwrap_err();
            assert!(why.contains("approval required (skipped because `if_allowed: true`; no ask was raised): ") && why.contains(held_by), "{call}: {why}");
            assert!(!why.contains("app-key-value"), "{call}: {why}");
            assert!(!why.contains("The input schema of") && !why.contains("Expected:"), "{call}: no wrong argument: {why}");
            assert!(!w.holds(), "{call}: held for no job");
            assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "{call}: nothing spent");
            assert_eq!(rows().await, before, "{call}: nobody asked, no job made");
        }

        // The same lease named again, `if_allowed` left out or off: asked, as
        // the first to name it, and held for the job it asks for.
        let raised = w.start("c3", on_machine).await.unwrap();
        assert_eq!(raised["output"]["kind"], "raised", "{raised}");
        assert!(w.holds());
        assert_eq!(rows().await, (before.0 + 1, before.1));
        w.end();
    }

    /// `if_allowed` with `wait_ms`: a command that would be asked is refused
    /// at once, with no job to wait for, nobody asked and no job made. Nor is
    /// its idempotency key taken by the refusal: once the member allows the
    /// command, the same call under the same key starts it, once.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_start_only_if_allowed_never_waits_nor_spends_its_key_when_refused() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("if-allowed-wait", &thread, &["app-key-value-0"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("if-allowed-wait") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let _seen = stand_in(&w.way, &node, "unused");
        let rows = async || w.way.record.read(|store| Ok((store.all::<Ask>()?.len(), store.all::<pill_proto::Job>()?.len()))).await.unwrap();
        let before = rows().await;

        let only = json!({ "command": "uptime", "sandbox": null, "secret_leases": [], "node": node, "if_allowed": true, "idempotency_key": "uptime-1" });
        let mut waits = only.clone();
        waits["wait_ms"] = json!(600_000);
        // Well under the ten minutes it would wait for a job's end.
        let why = tokio::time::timeout(Duration::from_secs(60), w.start("c1", waits)).await.expect("refused, never waited on").unwrap_err();
        assert!(why.contains("approval required (skipped because `if_allowed: true`; no ask was raised): no active standing approval covers remote commands"), "{why}");
        assert_eq!(rows().await, before, "nobody asked, no job made");

        let standing = json!({ "scope": { "kind": "workspace" }, "text": "Commands on the mac", "kind": { "kind": "standing", "standing": { "gate": format!("job.remote:{node}:-") } } });
        w.way.send(w.member.clone(), None, "rule.add", standing, vec![]).await.unwrap();
        let ran = w.start("c2", only.clone()).await.unwrap();
        assert!(ran["output"]["kind"] == "created" && ran["replayed"].is_null(), "the refusal was not kept under its key: {ran}");
        let again = w.start("c3", only).await.unwrap();
        assert!(again["output"]["row"]["id"] == ran["output"]["row"]["id"] && again["replayed"] == true, "{again}");
        assert_eq!(rows().await, (before.0, before.1 + 1), "one job, nobody asked");
        w.end();
    }

    /// `#92197` Minor 1: a node's `job_start` naming a lease has begun by the
    /// time the lease is held for it, so its node giving up on it while it
    /// waits for the record's writer lets it finish, never leaving the lease
    /// held for a job that is never started. A node's call, not one on the
    /// hub's socket: only that is kept in flight, to be given up on.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_nodes_job_start_is_begun_before_its_lease_is_held() {
        use pill_proto::transcript::EntryBody;
        use pill_proto::wire::{CancelToolCall, EntryFrame, ToolCallFrame};
        async fn until(what: &str, holds: impl Fn() -> bool) {
            for _ in 0..400 {
                if holds() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("never: {what}");
        }
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("begun-held", &thread, &["app-key-value-0"]).await;
        w.provider().await;
        // Its thread runs on a node, whose call this is.
        let node = NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let piece = EntryFrame { thread: thread.clone(), seq: 1, at: 1, block: 1, open: false, entry: Some(EntryBody::Text { text: "hi".into() }), detail: None, turn: None, ask: None, retract: false };
        let _ = w.hub.transcripts.take(&node, &piece);
        assert_eq!(w.hub.transcripts.view(&thread).and_then(|view| view.runner()).as_ref(), Some(&node), "the premise");

        // The record's writer held, its readers free.
        let (inside, entered) = tokio::sync::oneshot::channel::<()>();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let record = w.hub.record.clone();
        let holding = tokio::spawn(async move {
            let hold = move |_: &_| {
                let _ = inside.send(());
                let _ = gate.recv_timeout(Duration::from_secs(30));
                Ok(())
            };
            record.maintain(hold).await
        });
        entered.await.expect("the writer held");
        // One that keeps its sandbox: asked of the member, its lease held.
        let arguments = json!({ "thread": thread, "command": "env", "sandbox": { "upload": false, "keep": true }, "secret_leases": [{ "ask": w.leases[0].ask, "lease_id": w.leases[0].lease_id, "target_host": "api.example.com" }] });
        w.hub.tools.call(node.clone(), ToolCallFrame { call: "c1".into(), thread: thread.clone(), tool: "job_start".into(), arguments, at: w.clock.now() });
        until("its lease held", || w.holds()).await;
        assert_eq!(w.hub.tools.started_for_tests(&thread, "c1"), Some(true), "begun before its lease was held");
        until("it waits for the writer", || w.hub.tools.in_flight_times_for_tests(&thread, "c1").is_some_and(|times| times.phase == crate::record::CallPhase::StoreWriteWait)).await;

        // Its node gives it up: let finish, its lease the job's it asks for.
        w.hub.tools.cancel(&node, &CancelToolCall { call: "c1".into(), thread: thread.clone() });
        assert_eq!(w.hub.tools.started_for_tests(&thread, "c1"), Some(true), "still in flight");
        release.send(()).unwrap();
        holding.await.unwrap().unwrap();
        until("it is done", || w.hub.tools.in_flight_for_tests() == 0).await;
        let by = crate::tools::command_id(&thread, "c1", "job.start", None);
        assert!(w.way.record.read(move |store| store.recorded(&by)).await.unwrap(), "the record took it");
        assert!(w.holds(), "held for the job it asks for");
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)]);
        w.end();
    }

    /// `#55933` Minor 5: the lease of a job the member says no to, or whose
    /// ask is withdrawn, is let go at once, for another job to name.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_declined_jobs_lease_is_let_go_at_once() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("declined", &thread, &["app-key-value-0"]).await;
        w.provider().await;
        let asked = json!({ "sandbox": { "upload": false, "keep": true } });
        for (call, withdraw) in [("c1", false), ("c2", true)] {
            let raised = w.start(call, asked.clone()).await.unwrap();
            assert_eq!(raised["output"]["kind"], "raised", "{raised}");
            assert!(w.holds(), "{call}");
            let ask = raised["output"]["ask"]["id"].clone();
            if withdraw {
                w.way.send(Actor::Thread { thread: thread.clone() }, None, "ask.withdraw", json!({ "ask": ask, "note": "not needed" }), vec![]).await.unwrap();
            } else {
                // A question answered elsewhere lets go of nothing.
                fulfil(&w.way, &w.leases[0].ask).await;
                assert!(w.holds());
                let part = raised["output"]["ask"]["parts"][0]["id"].clone();
                w.way.send(w.member.clone(), None, "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "no" }, "through": "web" }), vec![]).await.unwrap();
            }
            w.until_let_go().await;
            assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "his yes to the lease may still be used");
        }
        // Held for a later job, the earlier no lets go of nothing.
        let raised = w.start("c3", asked).await.unwrap();
        let row = w.way.record.read(|store| store.all::<Ask>()).await.unwrap().into_iter().find(|ask| matches!(ask.parts[0].answer.as_ref().map(|a| &a.value), Some(AnswerValue::No))).unwrap();
        fulfil(&w.way, &row.id).await;
        assert!(w.holds(), "held for the job asked for since");
        // Yes to that one: the job it starts is the one its lease is held
        // for. Its provider makes no sandbox, so it is let go, not spent.
        let part = raised["output"]["ask"]["parts"][0]["id"].clone();
        w.way.send(w.member.clone(), None, "ask.answer", json!({ "ask": raised["output"]["ask"]["id"], "part": part, "value": { "kind": "yes" }, "through": "web" }), vec![]).await.unwrap();
        w.until_let_go().await;
        let job = w.way.record.read(|store| store.all::<Job>()).await.unwrap().pop().expect("started on his yes");
        assert_eq!(w.way.files().unwrap().jobs().unwrap().started_by(&job).await, crate::tools::command_id(&thread, "c3", "job.start", None));
        assert!(!job.log.clone().unwrap_or_default().contains("no longer held"), "{:?}", job.log);
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)]);
        w.end();
    }

    /// A program that may leave a process with its environment behind is
    /// never given a lease, whatever else holds: nothing is spent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_program_that_leaves_a_process_behind_is_never_given_a_lease() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("leaves", &thread, &["app-key-value-0"]).await;
        let node = NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        assert_eq!(LEAVES_A_PROCESS, ["agent-browser", "blender", "comfyui", "docker", "flyctl", "shopify", "your-browser"]);
        for id in LEAVES_A_PROCESS {
            assert!(catalog().get(id).is_some(), "{id} is a built-in");
            for said in [(*id).to_owned(), format!(" {}", id.to_ascii_uppercase())] {
                let run = IntegrationRunSpec { integration_id: said.clone(), allowed_hosts: vec!["api.example.com".into()], ..IntegrationRunSpec::default() };
                let why = lease_for_exec(&w.way, &thread, &w.leases[0], &said, &run, &node, std::future::ready(Ok(()))).await.unwrap_err();
                assert!(why.contains("never given to it"), "{said}: {why}");
            }
        }
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)]);
        assert!(w.way.secret_leases.is_sealed(&w.leases[0].lease_id));
        w.end();
    }

    /// `#85507` M1: a target that takes no lease, and a variable its own
    /// manifest sets, are known from the catalog as the ask is raised; and
    /// nothing a real run would take is refused there.
    #[test]
    fn what_no_run_of_an_integration_takes_is_known_from_its_manifest() {
        let of = |id: &str, env: Option<&str>| never_takes(catalog().get(id).unwrap(), env);
        // Its own sign-in, and a name of its program's family.
        for (id, env, why) in [("cloudflare", "CLOUDFLARE_API_TOKEN", "signs in with"), ("github", "GH_USER", "a setting of its own")] {
            let said = of(id, Some(env)).unwrap_or_else(|| panic!("{id}: {env}"));
            assert!(said.contains(env) && said.contains(why) && said.contains("`job_start`"), "{said}");
        }
        for env in [None, Some("LEASED_VALUE"), Some("CF_API_KEY"), Some("ORIGIN_CA_SECRET")] {
            assert_eq!(of("cloudflare", env), None, "{env:?}");
        }
        // One no integration takes is the record's to refuse, in its words.
        for env in ["PATH", "CLOUDFLARE_ZONE", "api_token"] {
            assert_eq!(of("cloudflare", Some(env)), None, "{env}");
        }
        // Nor one longer than it takes, a name of its program's family or not.
        let long = |chars: usize| format!("GH_{}_USER", "A".repeat(chars - 8));
        assert!(of("github", Some(&long(SECRET_ENV_MOST))).is_some_and(|why| why.contains("a setting of its own")));
        assert_eq!(of("github", Some(&long(SECRET_ENV_MOST + 1))), None);
        // Targets that take none, whatever its name, or with none named.
        for env in [None, Some("LEASED_VALUE")] {
            for id in LEAVES_A_PROCESS {
                assert!(of(id, env).is_some_and(|why| why.contains("may leave a program running")), "{id}");
            }
            for id in ["bitwarden", "openbao"] {
                assert!(of(id, env).is_some_and(|why| why.contains("by the hub alone")), "{id}");
            }
            // Read-only alone, with no list of reads: no run may take one.
            // Signed in or with no sign-in at all, it is told what to do
            // instead, and never to run it at a level it does not offer.
            for id in ["beancount", "diff-pdf", "google-places", "lighthouse", "scancode-toolkit", "tailscale"] {
                let why = of(id, env).unwrap_or_else(|| panic!("{id}"));
                assert!(why.contains("lists no read-only commands") && why.contains("its sign-in or the program itself"), "{why}");
                assert!(why.contains("`target_integration` left out") && why.contains("`job_start`") && !why.contains("above read-only"), "{why}");
            }
            // One that offers more is left to its run, whose level decides.
            for id in ["digitalocean", "hetzner-cloud", "linode"] {
                assert_eq!(of(id, env), None, "{id}");
                let why = read_only_takes_none(catalog().get(id).unwrap());
                assert!(why.contains("run it above read-only") && why.contains("`job_start`"), "{why}");
            }
        }
        let (mut servers, mut own, mut planned) = (0, 0, 0);
        for entry in catalog().iter() {
            if super::super::is_mcp(entry) {
                servers += 1;
                assert!(never_takes(entry, Some("LEASED_VALUE")).is_some(), "{}", entry.id);
                continue;
            }
            let secrets = entry.manifest.secret_envs();
            for env in &secrets {
                own += 1;
                assert!(lease_env_never_taken(Some(&entry.id), env) || never_takes(entry, Some(env)).is_some(), "{}: {env}", entry.id);
            }
            if never_takes(entry, None).is_some() {
                continue;
            }
            let Ok(run) = super::super::plan_run(entry, "default", &["x".to_owned()]) else { continue };
            planned += 1;
            let program = run.program.to_ascii_uppercase();
            let names = [format!("{program}_USER"), format!("{program}_TOKEN"), "GH_USER".into(), "NEW_PASSWORD".into(), "LEASED_VALUE".into(), "DB_USER".into()];
            for env in secrets.iter().chain(&names) {
                assert!(never_takes(entry, Some(env)).is_none() || ephemeral_env_reserved(&run, env), "{}: {env} is one its run takes", entry.id);
            }
        }
        assert!(servers > 100 && own > 40 && planned > 80, "{servers} servers, {own} secrets, {planned} programs");
    }

    /// `#86150` M2: a host no run of the target reaches is known from its
    /// manifest, where no profile may add one; any other is left to its run.
    #[test]
    fn a_host_no_run_of_an_integration_reaches_is_known_from_its_manifest() {
        let of = |id: &str, host: &str| never_reaches(catalog().get(id).unwrap(), host);
        for (id, host) in [("cloudflare", "api.cloudflare.com"), ("cloudflare", " API.Cloudflare.com:443 "), ("github", "raw.githubusercontent.com")] {
            assert_eq!(of(id, host), None, "{id}: {host}");
        }
        for (id, host, reaches) in [("cloudflare", "cloudflare.com", "api.cloudflare.com"), ("cloudflare", "api.cloudflare.com.example.com", "api.cloudflare.com"), ("cloudflare", "192.0.2.7:443", "api.cloudflare.com"), ("cloudflare", "[2001:db8::7]:443", "api.cloudflare.com"), ("github", "githubusercontent.com", "*.githubusercontent.com"), ("wp-cli", "blog.example.com", "api.wordpress.org")] {
            let said = of(id, host).unwrap_or_else(|| panic!("{id}: {host}"));
            assert!(said.contains(&format!("for {host},")) && said.contains(reaches) && said.contains("`job_start`"), "{said}");
        }
        // One that names no host is given none, though it may reach a server
        // its own machine's settings name (a kubeconfig's cluster).
        for id in ["ffmpeg", "tailscale", "imessage", "kubectl", "helm", "mlflow"] {
            assert!(of(id, "api.example.com").is_some_and(|why| why.contains("names no host it reaches") && why.contains("`job_start`")), "{id}");
        }
        // A long list is cut, and said to be.
        let biomcp = super::super::manifest_hosts(&catalog().get("biomcp").unwrap().manifest);
        assert!(of("biomcp", "api.example.com").is_some_and(|why| why.contains(&format!(" and {} more)", biomcp.len() - HOSTS_SAID)) && !why.contains(&biomcp[HOSTS_SAID])));
        // One whose profile may name its server is its run's to refuse, as
        // is a plugin of the owner's; a host that is none is the record's.
        for id in ["gitlab", "forgejo", "argocd", "emails", "vdirsyncer", "aws"] {
            assert_eq!(of(id, "git.example.com"), None, "{id}");
        }
        for owned in [|m: &mut IntegrationManifest| m.built_in = false, |m: &mut IntegrationManifest| m.tier = super::super::IntegrationTier::Custom] {
            let mut entry = catalog().get("cloudflare").unwrap().clone();
            owned(&mut entry.manifest);
            assert_eq!(never_reaches(&entry, "cloudflare.com"), None);
        }
        for host in ["", "*.cloudflare.com", "https://cloudflare.com", "0.0.0.0"] {
            assert_eq!(of("cloudflare", host), None, "{host:?}");
        }
    }

    /// The host every value [`filled`] gives names, where its field takes one.
    const NEVER: &str = "never.example.com";

    /// Profiles of `entry` under `provider`, as the record keeps them, each
    /// with a value in every field it asks for: one for each option of its
    /// longest select. A field none of the values below fits fails, never
    /// left out: give it one.
    fn filled(entry: &Entry, provider: Option<&str>) -> Vec<IntegrationProfileRow> {
        let way = entry.manifest.way(provider).unwrap();
        let most = way.fields.iter().map(|field| field.options.len()).max().unwrap_or(0).max(1);
        (0..most)
            .map(|nth| {
                let mut fields = std::collections::BTreeMap::new();
                for field in way.fields {
                    let tried: Vec<String> = match field.options.len() {
                        0 => [format!("https://{NEVER}"), NEVER.into(), format!("sam@{NEVER}"), "never.myshopify.com".into(), "never".into(), "http://192.0.2.7:8188".into(), format!("1000.{}", "N".repeat(30))].into(),
                        some => vec![field.options[nth % some].value.clone()],
                    };
                    let fits = |value: &String| entry.manifest.check_given_fields(provider, &[(field.name.clone(), value.clone())].into()).is_ok();
                    let value = tried.into_iter().find(fits).unwrap_or_else(|| panic!("{}: no value here fits its {}", entry.id, field.name));
                    fields.insert(field.name.clone(), value);
                    if let Some(port) = &field.port {
                        fields.insert(port.name.clone(), "8443".into());
                    }
                }
                serde_json::from_value(json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV", "integration_id": entry.id, "name": "Work", "slug": "work", "provider": provider, "fields": fields, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
            })
            .collect()
    }

    /// Nothing a real run would reach is refused as the ask is raised: a
    /// run's hosts are its manifest's own wherever they are said to be
    /// fixed, whichever way in its profile takes and whatever it says there.
    #[test]
    fn no_run_of_fixed_hosts_ever_reaches_another() {
        let (mut fixed, mut offline, mut ways, mut said) = (0, 0, 0, 0);
        for entry in catalog().iter().filter(|entry| !super::super::is_mcp(entry)) {
            if !hosts_are_fixed(&entry.manifest) {
                assert_eq!(never_reaches(entry, "never.example.com"), None, "{}", entry.id);
                assert!(!super::super::runs_offline(&entry.manifest), "{}", entry.id);
                continue;
            }
            fixed += 1;
            let hosts = super::super::manifest_hosts(&entry.manifest);
            offline += usize::from(hosts.is_empty());
            assert!(never_reaches(entry, "never.example.com").is_some(), "{}", entry.id);
            for host in &hosts {
                assert_eq!(never_reaches(entry, &host.replace('*', "any")), None, "{}: {host}", entry.id);
            }
            let run = super::super::plan_run(entry, "default", &["x".to_owned()]).unwrap_or_else(|why| panic!("{}: {why}", entry.id));
            assert_eq!(run.allowed_hosts, hosts, "{}", entry.id);
            for way in entry.manifest.auth.ways() {
                ways += 1;
                for row in filled(entry, way.provider) {
                    said += row.fields.len();
                    let planned = super::super::plan_profile_with_provider(entry, Some(&row), way.provider, run.clone()).unwrap_or_else(|why| panic!("{}: {why}", entry.id));
                    assert_eq!(planned.allowed_hosts, hosts, "{}: {:?} {:?}", entry.id, way.provider, row.fields);
                }
            }
        }
        assert!(fixed > 80 && offline > 30 && ways > 80 && said > 10, "{fixed} of fixed hosts, {offline} of none, {ways} ways in, {said} values");
        // Such values do add a host, where a profile may.
        let gitlab = catalog().get("gitlab").unwrap();
        let run = super::super::plan_run(gitlab, "default", &["x".to_owned()]).unwrap();
        for way in gitlab.manifest.auth.ways() {
            let planned = super::super::plan_profile_with_provider(gitlab, filled(gitlab, way.provider).first(), way.provider, run.clone()).unwrap();
            assert!(planned.allowed_hosts.iter().any(|host| host == NEVER), "{:?}: {:?}", way.provider, planned.allowed_hosts);
        }
    }

    /// A plugin of the owner's kept as `id`, in test: the template pill ships
    /// for one, which signs in with `EXAMPLE_TOKEN`.
    fn owned_in_test(way: &WayIn, id: &str) {
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
        let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap();
        manifest["id"] = json!(id);
        manifest["name"] = json!("Weatherdesk");
        let text = manifest.to_string();
        let plugin = StoredCustomPlugin {
            id: id.into(),
            node: NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
            file: "/home/sam/weatherdesk/pill-plugin.json".into(),
            state: CustomPluginState::Test,
            from: "file".into(),
            written_by: None,
            manifest_sha256: sha256_of(&text),
            manifest_json: text,
            icon_svg: None,
            added_at: 1,
            approved_at: None,
        };
        way.custom_plugins.add(plugin).unwrap();
    }

    /// `#85507` M1, `#86150` M2 and M3: such an ask is refused as it is
    /// raised, with nothing raised; one its target could take is raised. On a
    /// hub that offers no leases it is raised as it was: its run is told that
    /// first. None is ever added to an ask, or put in one's place: the record
    /// refuses that, in its own words.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_its_target_never_takes_is_refused_as_it_is_asked_for() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        for offered in [true, false] {
            let w = Lent::on(if offered { "target-asked" } else { "target-unoffered" }, &thread, &["app-key-value-0"], offered).await;
            let part_on = |host: &str, target: Value, env: Value| json!({ "kind": "secret_lease", "vault_integration": "keeper", "item_name": "The key", "target_host": host, "ttl_secs": 600, "why": "Rotate the key", "target_integration": target, "env": env });
            let part = |target: Value, env: Value| part_on("api.cloudflare.com", target, env);
            let agent = Actor::Thread { thread: thread.clone() };
            let raise = async |title: &str, parts: Value| w.way.send(agent.clone(), None, "ask.raise", json!({ "thread": thread, "title": title, "context": "Rotating the key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": parts }), vec![]).await;
            let asks = async || w.way.record.read(|store| store.all::<Ask>()).await.unwrap().len();
            let before = asks().await;
            let refused = [
                ("cloudflare", json!("CLOUDFLARE_API_TOKEN"), "signs in with"),
                ("Cloudflare", json!("CLOUDFLARE_API_TOKEN"), "signs in with"),
                ("docker", json!("LEASED_VALUE"), "may leave a program running"),
                ("openbao", json!("LEASED_VALUE"), "by the hub alone"),
                ("telegram", Value::Null, "is an MCP server"),
                ("cloudfare", json!("LEASED_VALUE"), "no integration `cloudfare` in the catalog: `integration_catalog` lists them"),
                ("dev.pill.cloudflare", Value::Null, "no integration `dev.pill.cloudflare` in the catalog"),
                ("ffmpeg", json!("LEASED_VALUE"), "names no host it reaches"),
                ("github", json!("LEASED_VALUE"), "does not reach (it reaches github.com, "),
            ];
            if !offered {
                assert!(raise("Lend it to Cloudflare?", json!([part(json!("cloudflare"), json!("CLOUDFLARE_API_TOKEN"))])).await.is_ok());
                assert!(raise("Lend it to one unknown?", json!([part(json!("cloudfare"), json!("LEASED_VALUE"))])).await.is_ok());
                assert!(raise("Lend it for another host?", json!([part_on("cloudflare.com", json!("cloudflare"), json!("LEASED_VALUE"))])).await.is_ok());
                w.end();
                continue;
            }
            for (target, env, why) in &refused {
                // Behind one that is fine, too.
                let parts = json!([part(json!("cloudflare"), json!("LEASED_VALUE")), part(json!(target), env.clone())]);
                let said = raise("Lend it?", parts).await.unwrap_err().to_string();
                assert!(said.contains(why), "{target:?}: {said}");
            }
            let said = raise("Lend it?", json!([part_on("cloudflare.com", json!("cloudflare"), json!("LEASED_VALUE"))])).await.unwrap_err().to_string();
            assert!(said.contains("for cloudflare.com, which") && said.contains("api.cloudflare.com"), "{said}");
            // What no integration takes, or is, keeps the record's own words.
            let long = format!("CLOUDFLARE_{}_TOKEN", "A".repeat(SECRET_ENV_MOST));
            for (target, env, why) in [("cloudflare", "PATH", "`target_integration` may be given"), ("cloudflare", long.as_str(), "at most 128 characters"), ("not an id", "LEASED_VALUE", "that is an integration's id"), (" Cloudflare ", "CLOUDFLARE_API_TOKEN", "that is an integration's id"), (" cloudfare ", "LEASED_VALUE", "that is an integration's id")] {
                let said = format!("{:?}", raise("Lend it?", json!([part(json!(target), json!(env))])).await.unwrap_err());
                assert!(said.contains(why), "{target} {env}: {said}");
            }
            // A plugin of the owner's is as one unknown while it is in test:
            // no agent runs it yet.
            const OWNED: &str = "com.example.weatherdesk";
            owned_in_test(&w.way, OWNED);
            let lend_owned = |env: &str| json!([part_on("git.example.com", json!(OWNED), json!(env))]);
            let said = raise("Lend it?", lend_owned("LEASED_VALUE")).await.unwrap_err().to_string();
            assert!(said.contains(&format!("no integration `{OWNED}` in the catalog")), "{said}");
            assert_eq!(asks().await, before, "none was raised");
            // Approved, it is lent to, for any host: its manifest, which may
            // change before the run, is that run's to check. Never as what
            // it signs in with.
            w.way.custom_plugins.update(OWNED, |plugin| plugin.state = CustomPluginState::Ok).unwrap().expect("kept");
            let said = raise("Lend it?", lend_owned("EXAMPLE_TOKEN")).await.unwrap_err().to_string();
            assert!(said.contains("signs in with"), "{said}");
            assert_eq!(asks().await, before, "none was raised");
            assert!(raise("Lend it to the weather desk?", lend_owned("LEASED_VALUE")).await.is_ok());
            // A server its profile may name is its run's to check.
            assert!(raise("Lend it to GitLab?", json!([part_on("git.example.com", json!("gitlab"), json!("LEASED_VALUE"))])).await.is_ok());
            // Lent to none, its sign-in's name is a job's to take.
            assert!(raise("Lend it to a job?", json!([part(Value::Null, json!("CLOUDFLARE_API_TOKEN"))])).await.is_ok());
            let raised = raise("Lend it to Cloudflare?", json!([part(json!("cloudflare"), json!("NEW_API_TOKEN"))])).await.unwrap();
            let Output::Raised { ask } = raised.output else { panic!() };
            // A lease added or replaced is the record's to refuse, whether or
            // not its target could take it: never told to name another `env`.
            for (field, id) in [("add_parts", "p2"), ("replace_parts", "p1")] {
                for env in ["CLOUDFLARE_API_TOKEN", "LEASED_VALUE"] {
                    let mut lease = part(json!("cloudflare"), json!(env));
                    lease["id"] = json!(id);
                    let said = w.way.send(agent.clone(), None, "ask.update", json!({ "ask": ask.id, "reason": "Its own name", field: [lease] }), vec![]).await.unwrap_err().to_string();
                    assert!(said.contains("withdraw the ask and raise a new one") && !said.contains("name another"), "{field} {env}: {said}");
                }
            }
            let PartSpec::SecretLease { env, .. } = part_of(&w.way, &ask.id).await else { panic!() };
            assert_eq!(env.as_deref(), Some("NEW_API_TOKEN"));
            w.end();
        }
    }

    /// `#88066` M2: a lease for an integration its thread may use only where
    /// its sign-in alone keeps it to reads is refused as it is asked for, not
    /// once the member has opened his vault for it. One use that could take
    /// it, signed in now or not, is enough to ask; so is none at all yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_no_use_its_thread_has_could_take_is_refused_as_it_is_asked_for() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("use-asked", &thread, &["app-key-value-0"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-use-asked") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = row.id;
        let owner = async |name: &str, args: Value| w.way.send(w.member.clone(), None, name, args, vec![]).await.unwrap();
        let give = async |id: &str, tier: &str| owner("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": id, "all_profiles": true, "max_capability_tier": tier })).await;
        let add = async |id: &str, slug: &str, tier: &str| owner("integration.profile_add", json!({ "integration_id": id, "name": slug, "slug": slug, "account_label": "octo", "capability_tier": tier })).await;
        // The ask's thread left out is the one that asks.
        let raise = async |target: Value, host: &str, named: bool| {
            let part = json!({ "kind": "secret_lease", "vault_integration": "keeper", "item_name": "The key", "target_host": host, "ttl_secs": 600, "why": "Rotate the key", "target_integration": target, "env": "LEASED_VALUE" });
            let mut args = json!({ "title": "Lend the key?", "context": "Rotating the key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": [part] });
            if named {
                args["thread"] = json!(thread);
            }
            w.way.send(Actor::Thread { thread: thread.clone() }, None, "ask.raise", args, vec![]).await.map_err(|why| why.to_string())
        };
        let hetzner = async |named: bool| raise(json!("hetzner-cloud"), "api.hetzner.cloud", named).await;
        let asks = async || w.way.record.read(|store| store.all::<Ask>()).await.unwrap().len();
        let refused = async |when: &str| {
            let before = asks().await;
            for named in [true, false] {
                let why = hetzner(named).await.expect_err(when);
                assert!(why.contains("lists no read-only commands") && why.contains("run it above read-only") && why.contains("`job_start`"), "{when}: {why}");
            }
            assert_eq!(asks().await, before, "{when}: none was raised");
        };

        assert!(hetzner(true).await.is_ok(), "not connected: it may ask for both");
        owner("thread.set_target", json!({ "thread": thread, "target": format!("node:{node}") })).await;
        for id in ["hetzner-cloud", "github"] {
            owner("integration.connect", json!({ "integration_id": id, "default_node": node })).await;
            add(id, "viewer", "read_only").await;
        }
        assert!(hetzner(true).await.is_ok(), "given no use of it: it may ask for both");
        for id in ["hetzner-cloud", "github"] {
            give(id, "admin").await;
        }
        refused("its one profile is read-only").await;
        // Signed in too: counted among the uses that run now.
        let viewer = w.way.record.read(|store| store.integration_profiles_of("hetzner-cloud")).await.unwrap().remove(0);
        assert!(!viewer.auth_state.usable(), "the premise, not checked until now: {viewer:?}");
        signed_in(&w.way, &viewer.id).await;
        let viewer = w.way.record.read(|store| store.integration_profiles_of("hetzner-cloud")).await.unwrap().remove(0);
        assert!(viewer.auth_state.usable(), "the premise, signed in: {viewer:?}");
        refused("its one profile is read-only, and signed in").await;
        // A list of reads holds such a run whatever it is given; and a job
        // takes a lease lent to no integration.
        assert!(raise(json!("github"), "api.github.com", true).await.is_ok(), "its list holds it");
        assert!(raise(Value::Null, "api.hetzner.cloud", true).await.is_ok(), "lent to none");

        add("hetzner-cloud", "work", "standard").await;
        assert!(hetzner(true).await.is_ok(), "one profile may take it");
        give("hetzner-cloud", "read_only").await;
        refused("its grant is read-only").await;
        give("hetzner-cloud", "standard").await;
        assert!(hetzner(false).await.is_ok(), "given back");
        w.end();
    }

    /// `#101022` P2-1: what a thread may use is told, as a lease is asked
    /// for, only to who may ask for it: the member, itself, or one it answers
    /// to. Any other thread naming it, and a contact's conversation naming
    /// any, is refused by the record as it would be had it named none there is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_asked_for_another_thread_tells_nothing_of_what_that_thread_may_use() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("use-untold", &thread, &["app-key-value-0"]).await;
        let owner = async |name: &str, args: Value| w.way.send(w.member.clone(), None, name, args, vec![]).await.unwrap().output;
        let made = async |args: Value| match owner("thread.create", args).await {
            Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let Output::Created { row: node } = owner("node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-use-untold") })).await else { panic!() };
        let node = node.id;
        let other = made(json!({ "title": "Elsewhere", "harness": "a-harness" })).await;
        let helper = made(json!({ "title": "Helps elsewhere", "harness": "a-harness", "parent": { "thread": other, "as": "helper" } })).await;
        for thread in [&thread, &other, &helper] {
            owner("thread.set_target", json!({ "thread": thread, "target": format!("node:{node}") })).await;
        }
        owner("integration.connect", json!({ "integration_id": "hetzner-cloud", "default_node": node })).await;
        owner("integration.profile_add", json!({ "integration_id": "hetzner-cloud", "name": "viewer", "slug": "viewer", "account_label": "octo", "capability_tier": "read_only" })).await;
        owner("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "hetzner-cloud", "all_profiles": true, "max_capability_tier": "admin" })).await;

        let raise = async |by: Actor, named: &ThreadId| {
            let part = json!({ "kind": "secret_lease", "vault_integration": "keeper", "item_name": "The key", "target_host": "api.hetzner.cloud", "ttl_secs": 600, "why": "Rotate the key", "target_integration": "hetzner-cloud", "env": "LEASED_VALUE" });
            let args = json!({ "thread": named, "title": "Lend the key?", "context": "Rotating the key needs it for a minute; approving lends it to this thread alone.", "blocking": false, "parts": [part] });
            w.way.send(by, None, "ask.raise", args, vec![]).await.expect_err("none is raised")
        };
        let by = |thread: &ThreadId| Actor::Thread { thread: thread.clone() };
        let told = |why: &Rejected| matches!(why, Rejected::Invalid { .. }) && why.to_string().contains("lists no read-only commands");

        for (who, named) in [(by(&thread), &thread), (w.member.clone(), &thread), (by(&other), &other), (by(&other), &helper)] {
            let why = raise(who.clone(), named).await;
            assert!(told(&why), "{who:?} may ask for {named}: {why}");
        }
        let nobody = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAW").unwrap();
        let unknown = raise(by(&other), &nobody).await;
        assert!(matches!(unknown, Rejected::NotAllowed { .. }), "{unknown:?}");
        // Nor does a helper answer for the thread that started it.
        for (who, named) in [(&other, &thread), (&thread, &other), (&helper, &other)] {
            let why = raise(by(who), named).await;
            assert!(matches!(why, Rejected::NotAllowed { .. }), "{who} names {named}: {why:?}");
            assert_eq!(why.to_string(), unknown.to_string(), "{who} names {named}: as one that is not there");
        }

        // The same thread, now a contact's, opened by a channel: told how it
        // asks instead, whichever it names, itself and its helper too.
        let raw = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        let origin = json!({ "kind": "channel", "channel": "sms", "contact": "ctc_01JD00000000000000000000E1" });
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.origin', json(?1)) WHERE id = ?2", rusqlite::params![origin.to_string(), other.as_str()]).unwrap(), 1);
        drop(raw);
        for named in [&other, &helper, &thread, &nobody] {
            let why = raise(by(&other), named).await;
            assert!(matches!(why, Rejected::NotAllowed { .. }) && why.to_string().contains("this is a contact's conversation"), "a contact's names {named}: {why:?}");
        }
        w.end();
    }

    /// `#90631` Minor 2: every lease of a job is checked before any vault is
    /// read, its machine there: one that is over costs the live one before it
    /// neither its read nor its life.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn every_lease_of_a_job_is_checked_before_any_is_read() {
        let w = Opened::with("checked-first", "bao-leased-value-0123", true).await;
        w.answer("yes").await;
        w.until_sealed("p1").await;
        w.unlock_part("p2", "s.bao-token-value").await.unwrap();
        w.answer_part("p2", "yes").await.unwrap();
        w.until_sealed("p2").await;
        let of = async |part: &str| LeaseAsk { ask: w.ask.clone(), lease_id: w.lease_of(part).await, env: None, target_host: Some("api.example.com".into()) };
        let (live, over) = (of("p1").await, of("p2").await);
        // The second used, on the record alone; the hub started again, its
        // vault open, so a read of the first would be given its item.
        let status = AskSecretLeaseStatus { ask: w.ask.clone(), part: "p2".into(), vault_state: None, vault_unlocked_until: None, lease_id: Some(over.lease_id.clone()), lease_expires_at: None, lease_status: Some(SecretLeaseStatus::Used), verified_via: None };
        secret_leases::send_status(&w.way, status).await.unwrap();
        w.way.secret_leases.forget_all();
        w.seen.lock().unwrap().open = true;
        let fetched = || w.ops().iter().filter(|op| **op == "fetch").count();
        let before = fetched();
        let start = async |leases: &[LeaseAsk]| stage_job_leases(&w.way, &w.thread, "call-1", leases, &mut json!({ "command": "env", "node": w.node })).await;

        let why = start(&[live.clone(), over.clone()]).await.unwrap_err();
        assert!(why.starts_with("the secret lease was not given: "), "{why}");
        assert_eq!(fetched(), before, "no vault was read: {:?}", w.ops());
        assert!(!w.way.secret_leases.is_sealed(&live.lease_id));
        assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Active), "the live one is as it was");
        let jobs = w.way.files().unwrap().jobs().cloned().unwrap();
        assert!(!jobs.holds_lease(&live.lease_id) && !jobs.holds_lease(&over.lease_id), "neither held");

        // Alone, it is read.
        start(std::slice::from_ref(&live)).await.unwrap();
        assert_eq!(fetched(), before + 1);
        assert!(w.way.secret_leases.is_sealed(&live.lease_id));
        w.end();
    }

    /// `#88066` N1: a grant lowered, or taken back, while a run waits for its
    /// lease's item to be read from a slow vault sends nothing and spends
    /// nothing; given back, the same lease runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_grant_lowered_while_a_lease_is_read_runs_nothing_and_spends_nothing() {
        let mut w = Opened::new("lowered-meanwhile", "bao-leased-value-0123").await;
        let owner = async |way: &WayIn, member: &Actor, name: &str, args: Value| way.send(member.clone(), None, name, args, vec![]).await.unwrap();
        owner(&w.way, &w.member, "thread.set_target", json!({ "thread": w.thread, "target": format!("node:{}", w.node) })).await;
        owner(&w.way, &w.member, "integration.connect", json!({ "integration_id": "github", "default_node": w.node })).await;
        let lease = w.lend("api.github.com").await;
        let give = async |tier: &str| owner(&w.way, &w.member, "integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": tier })).await;
        let call = json!({ "integration": "github", "args": ["pr", "merge", "7"], "secret_lease": { "ask": w.ask, "lease_id": lease } });

        for taken_back in [false, true] {
            give("standard").await;
            let ran = w.run_waiting(&call).await;
            if taken_back {
                owner(&w.way, &w.member, "integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github" })).await;
            } else {
                give("read_only").await;
            }
            w.seen.lock().unwrap().slow = false;
            let why = ran.await.unwrap().unwrap_err();
            assert!(why.ends_with("(the secret lease was not used)"), "{why}");
            assert_eq!(why.contains("changed while the secret lease was readied"), !taken_back, "{why}");
            assert!(!w.ops().contains(&"exec"), "nothing was sent: {:?}", w.ops());
            assert!(w.way.secret_leases.is_sealed(&lease), "its item read, and kept");
            assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Active));
        }

        give("standard").await;
        let answer = w.run(&call).await.unwrap().unwrap();
        assert_eq!(answer["secret_lease_env"], "LEASED_VALUE", "{answer}");
        assert_eq!(w.seen.lock().unwrap().ephemeral, vec![("LEASED_VALUE".to_owned(), "bao-leased-value-0123".to_owned())]);
        assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Used));
        w.end();
    }

    /// `#101022` Minor 1: what a profile's run is planned on (the server its
    /// own values name here) changed while the run waits for its lease sends
    /// nothing, and spends nothing: its sign-in there is not checked yet, and
    /// one checked there since is still not what the run was planned on. Put
    /// back, the same lease runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_profiles_values_changed_while_a_lease_is_read_run_nothing_and_spend_nothing() {
        let mut w = Opened::new("values-meanwhile", "bao-leased-value-0123").await;
        let owner = async |way: &WayIn, member: &Actor, name: &str, args: Value| way.send(member.clone(), None, name, args, vec![]).await.unwrap();
        let (ours, theirs) = (json!({ "host": "git.example.com" }), json!({ "host": "git.example.org" }));
        for (name, args) in [
            ("thread.set_target", json!({ "thread": w.thread, "target": format!("node:{}", w.node) })),
            ("integration.connect", json!({ "integration_id": "gitlab", "default_node": w.node })),
            ("integration.profile_add", json!({ "integration_id": "gitlab", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "standard", "provider": "token", "fields": ours })),
            ("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "gitlab", "all_profiles": true, "max_capability_tier": "standard" })),
        ] {
            owner(&w.way, &w.member, name, args).await;
        }
        let profile = w.way.record.read(|store| store.integration_profiles_of("gitlab")).await.unwrap().remove(0).id;
        signed_in(&w.way, &profile).await;
        let lease = w.lend("git.example.com").await;
        let call = json!({ "integration": "gitlab", "profile": "work", "args": ["issue", "close", "7"], "secret_lease": { "ask": w.ask, "lease_id": lease } });

        for (checked_there, said) in [(false, "its sign-in is not checked yet"), (true, "changed while the secret lease was readied")] {
            let ran = w.run_waiting(&call).await;
            owner(&w.way, &w.member, "integration.profile_update", json!({ "profile": profile, "fields": theirs })).await;
            if checked_there {
                signed_in(&w.way, &profile).await;
            }
            w.seen.lock().unwrap().slow = false;
            let why = ran.await.unwrap().unwrap_err();
            assert!(why.contains(said) && why.ends_with("(the secret lease was not used)"), "{why}");
            assert!(!w.ops().contains(&"exec"), "nothing was sent: {:?}", w.ops());
            assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Active));

            owner(&w.way, &w.member, "integration.profile_update", json!({ "profile": profile, "fields": ours })).await;
            signed_in(&w.way, &profile).await;
        }

        let answer = w.run(&call).await.unwrap().unwrap();
        assert_eq!(answer["secret_lease_env"], "LEASED_VALUE", "{answer}");
        assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Used));
        w.end();
    }

    /// `#90631` Minor 1: `integration_exec` given a lease that is over, or
    /// for a host it does not reach, says so though its machine is away:
    /// only one it could still use is kept for when that is back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_run_with_a_lease_it_cannot_use_is_never_told_it_is_kept() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::to("exec-over-away", &thread, "api.github.com", &["app-key-value-0", "app-key-value-1", "app-key-value-2"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-exec-over-away") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        for (name, args) in [
            ("thread.set_target", json!({ "thread": thread, "target": format!("node:{}", row.id) })),
            ("integration.connect", json!({ "integration_id": "github", "default_node": row.id })),
            ("integration.connect", json!({ "integration_id": "cloudflare", "default_node": row.id })),
            ("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" })),
            ("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "cloudflare", "all_profiles": true, "max_capability_tier": "standard" })),
        ] {
            w.way.send(w.member.clone(), None, name, args, vec![]).await.unwrap();
        }
        let run = async |integration: &str, args: &[&str], lease: &LeaseAsk| super::super::exec(&w.way, &thread, &json!({ "integration": integration, "args": args, "secret_lease": { "ask": lease.ask, "lease_id": lease.lease_id } })).await.unwrap_err();
        for lease in &w.leases {
            let why = run("github", &["pr", "list"], lease).await;
            assert!(why.ends_with(" is away: the secret lease is kept for when it is back"), "live: {why}");
        }
        let why = run("cloudflare", &["zones", "list"], &w.leases[0]).await;
        assert!(why.contains("the secret lease is for api.github.com, which cloudflare does not reach"), "{why}");
        for (lease, ended) in [(&w.leases[0], SecretLeaseStatus::Revoked), (&w.leases[1], SecretLeaseStatus::Used)] {
            w.way.secret_leases.settle(w.way.secret_leases.binding(&lease.lease_id).unwrap(), ended);
            assert_eq!(run("github", &["pr", "list"], lease).await, refused(LeaseRefusal::of(ended)));
        }
        w.clock.advance(601_000);
        assert_eq!(run("github", &["pr", "list"], &w.leases[2]).await, refused(LeaseRefusal::Expired));
        w.end();
    }

    /// `#59115` Minor 2: a hub that does not offer leases says nothing of
    /// them to its agents and takes none; one that does says both.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hub_that_does_not_offer_leases_neither_says_nor_takes_them() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        for offered in [false, true] {
            let w = Lent::on(if offered { "offered" } else { "unoffered" }, &thread, &["app-key-value-0"], offered).await;
            assert_eq!(w.way.offers_feature(FEATURE), offered);
            w.provider().await;
            let list = w.hub.tools.listed();
            let takes = |tool: &str, field: &str| list.iter().find(|spec| spec.name == tool).unwrap().input["properties"].get(field).is_some();
            assert_eq!((takes("job_start", "secret_leases"), takes(super::super::EXEC_TOOL, "secret_lease")), (offered, offered));
            let started = w.start("c1", json!({})).await;
            let ran = super::super::exec(&w.way, &thread, &json!({ "integration": "github", "args": ["pr", "list"], "secret_lease": { "ask": w.leases[0].ask, "lease_id": w.leases[0].lease_id } })).await.unwrap_err();
            if offered {
                assert!(started.is_ok(), "{started:?}");
                assert!(!ran.contains(NOT_OFFERED), "{ran}");
            } else {
                assert_eq!(started.unwrap_err(), NOT_OFFERED);
                assert!(ran.contains(NOT_OFFERED), "{ran}");
                assert!(!w.holds());
                // One that names none starts as before.
                assert!(w.start("c3", json!({ "secret_leases": [] })).await.is_ok());
            }
            w.end();
        }
    }

    #[test]
    fn a_locked_vault_is_not_said_to_unlock_where_it_does_not() {
        let when = catalog().get("bitwarden").unwrap().recommend_when().unwrap().to_owned();
        assert!(when.contains("Inbox") && !without_unlock_said(&when).contains("Inbox"), "{when}");
        assert_eq!(without_unlock_said(&format!("Work is locked{}", pill_proto::integrations::UNLOCKED_IN_INBOX)), "Work is locked");
        assert_eq!(without_unlock_said("its vault is locked: suggest the owner unlock it, in plain words"), "its vault is locked");
        assert_eq!(without_unlock_said("not signed in: the member signs it in again in Settings"), "not signed in: the member signs it in again in Settings");
    }

    /// F3: a job of several leases takes all of them or none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_job_missing_one_lease_spends_none() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("several", &thread, &["app-key-value-0", "app-key-value-1"]).await;
        let jobs = w.way.files().unwrap().jobs().cloned().unwrap();
        jobs.stage_leases(&w.way, &thread, "call-1", w.staged()).unwrap();
        // The second ended since, its first still good.
        w.way.secret_leases.revoke(&w.leases[1].lease_id).unwrap();
        assert!(jobs.take_staged_leases(&thread, "call-1", &w.secrets()).await.unwrap_err().contains("revoked"));
        assert_eq!(w.statuses().await[0], Some(SecretLeaseStatus::Active));
        assert!(w.way.secret_leases.is_sealed(&w.leases[0].lease_id), "its value still there");
        // The registry's own word on it: all or none, and never one twice.
        let (now, first) = (w.way.clock.now(), w.leases[0].lease_id.as_str());
        let twice = w.way.secret_leases.take_all_sealed_for_run(&[(first, "api.example.com"), (first, "api.example.com")], &thread, now);
        assert_eq!(twice.err(), Some((1, LeaseRefusal::Used)));
        assert_eq!(w.way.secret_leases.status(first), Some(SecretLeaseStatus::Active));
        let taken = w.way.secret_leases.take_all_sealed_for_run(&[(first, "api.example.com")], &thread, now).unwrap();
        assert_eq!(taken[0].as_ref().unwrap().expose(), b"app-key-value-0");
        w.end();
    }

    /// F3: `integration_exec` spends no lease on a run its machine would
    /// refuse, or that it is not there to take.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_integrations_run_that_cannot_start_spends_no_lease() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("exec", &thread, &["app-key-value-0"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-exec") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let _seen = stand_in(&w.way, &node, "unused");
        let asked = w.leases[0].clone();
        let run = |defaults: &[(&str, &str)], files: &[(&str, &str)]| IntegrationRunSpec {
            integration_id: "example".into(),
            allowed_hosts: vec!["api.example.com".into()],
            env_defaults: defaults.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            profile_files: files.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            ..IntegrationRunSpec::default()
        };
        for held in [run(&[("API0_KEY", "x")], &[]), run(&[], &[("API0_KEY", "x")])] {
            let why = lease_for_exec(&w.way, &thread, &asked, "example", &held, &node, std::future::ready(Ok(()))).await.unwrap_err();
            assert!(why.contains("not a variable"), "{why}");
        }
        // `#62999`: never as another variable than the member's card showed, in a run
        // or a job.
        let renamed = LeaseAsk { env: Some("OTHER_KEY".into()), ..asked.clone() };
        let why = lease_for_exec(&w.way, &thread, &renamed, "example", &run(&[], &[]), &node, std::future::ready(Ok(()))).await.unwrap_err();
        assert!(why.contains("approved as API0_KEY, not OTHER_KEY"), "{why}");
        let why = stage_job_leases(&w.way, &thread, "call-1", std::slice::from_ref(&renamed), &mut json!({ "command": "env", "sandbox": {} })).await.unwrap_err();
        assert!(why.contains("approved as API0_KEY, not OTHER_KEY"), "{why}");
        assert!(w.way.outbox.take(&node, 1), "its machine goes away");
        let why = lease_for_exec(&w.way, &thread, &asked, "example", &run(&[], &[]), &node, std::future::ready(Ok(()))).await.unwrap_err();
        assert!(why.contains("is away"), "{why}");
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "nothing spent");
        let (line, _sent) = w.way.outbox.line();
        w.way.outbox.put(&node, 2, line);
        let (env, value) = lease_for_exec(&w.way, &thread, &asked, "example", &run(&[], &[]), &node, std::future::ready(Ok(()))).await.unwrap();
        assert_eq!((env.as_str(), value.expose()), ("API0_KEY", "app-key-value-0"));
        assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Used)]);
        w.end();
    }

    /// A lease for a run or a job on a machine that is away is kept for when
    /// it is back, though what the machine does is forgotten; one connected
    /// that never said it takes them is from before them. Neither spends it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_for_a_machine_away_is_kept_never_said_to_need_an_update() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("away", &thread, &["app-key-value-0"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-away") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let files = w.way.files().unwrap().clone();
        let run = IntegrationRunSpec { integration_id: "example".into(), allowed_hosts: vec!["api.example.com".into()], ..IntegrationRunSpec::default() };
        let refused = async || {
            let ran = lease_for_exec(&w.way, &thread, &w.leases[0], "example", &run, &node, std::future::ready(Ok(()))).await.unwrap_err();
            let mut args = json!({ "command": "env", "node": node });
            let started = stage_job_leases(&w.way, &thread, "call-1", &w.leases, &mut args).await.unwrap_err();
            assert!(args["secrets"].as_object().is_none_or(|named| named.is_empty()), "no lease named: {args}");
            assert!(!files.jobs().unwrap().holds_lease(&w.leases[0].lease_id), "nor held");
            assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "nothing spent");
            (ran, started)
        };
        let away = |(ran, started): (String, String)| {
            assert!(ran.ends_with(" is away: the secret lease is kept for when it is back"), "{ran}");
            assert_eq!(started, "its machine is away: the secret lease is kept for when it is back");
        };
        // Never heard of since the hub started, then gone and forgotten.
        away(refused().await);
        let _seen = stand_in(&w.way, &node, "unused");
        assert!(w.way.outbox.take(&node, 1), "its machine goes away");
        away(refused().await);
        files.forget_features(&node);
        away(refused().await);

        let (line, _sent) = w.way.outbox.line();
        files.note_features(&node, &[], false);
        w.way.outbox.put(&node, 2, line);
        let (ran, started) = refused().await;
        assert!(ran.contains("from before vault secret leases"), "{ran}");
        assert!(started.contains("from before jobs were given secrets"), "{started}");
        w.end();
    }

    /// A job's lease that is over is said to be, wherever the job was to run:
    /// never kept for when its machine is back, nor for its update.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_that_is_over_is_never_said_to_be_kept_for_a_machine_away() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("over-away", &thread, &["app-key-value-0", "app-key-value-1"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-over-away") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let start = async |lease: &LeaseAsk| stage_job_leases(&w.way, &thread, "call-1", std::slice::from_ref(lease), &mut json!({ "command": "env", "node": node })).await.unwrap_err();
        for lease in &w.leases {
            assert!(start(lease).await.contains("is away"), "live, its machine away");
        }
        // One ended by the owner, one spent.
        w.way.send(w.member.clone(), None, "integration.secret_lease_lock", json!({ "ask": w.leases[0].ask, "part": "p1" }), vec![]).await.unwrap();
        w.way.secret_leases.settle(w.way.secret_leases.binding(&w.leases[1].lease_id).unwrap(), SecretLeaseStatus::Used);
        let over = async |when: &str| {
            for lease in &w.leases {
                let why = start(lease).await;
                assert!(why.starts_with("the secret lease was not given: "), "{when}: {why}");
                assert!(!why.contains("away") && !why.contains("from before"), "{when}: {why}");
            }
        };
        over("away").await;
        let (line, _sent) = w.way.outbox.line();
        w.way.files().unwrap().note_features(&node, &[], false);
        w.way.outbox.put(&node, 1, line);
        over("connected, from before").await;
        w.end();
    }

    /// A live lease whose item is not read yet, the hub started again since
    /// its yes, is not read for a run or a job on a machine that is away,
    /// from before leases or out of its thread's reach: a read that fails
    /// would end it. It is read once that machine is there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_unread_lease_is_never_read_nor_ended_for_a_machine_not_there() {
        let w = Opened::new("unread-away", "bao-leased-value-0123").await;
        w.answer("yes").await;
        w.until_sealed("p1").await;
        let lease = LeaseAsk { ask: w.ask.clone(), lease_id: w.lease_of("p1").await, env: None, target_host: Some("api.example.com".into()) };
        let files = w.way.files().unwrap().clone();
        let run = IntegrationRunSpec { integration_id: "example".into(), allowed_hosts: vec!["api.example.com".into()], ..IntegrationRunSpec::default() };
        let start = async |node: &NodeId| stage_job_leases(&w.way, &w.thread, "call-1", std::slice::from_ref(&lease), &mut json!({ "command": "env", "node": node })).await;
        let exec = async || lease_for_exec(&w.way, &w.thread, &lease, "example", &run, &w.node, std::future::ready(Ok(()))).await;
        let kept = async |when: &str| {
            assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Active), "{when}: on the record");
            assert_eq!(w.way.secret_leases.status(&lease.lease_id), Some(SecretLeaseStatus::Active), "{when}: in the registry");
            assert!(!w.way.secret_leases.is_sealed(&lease.lease_id), "{when}: not read");
        };
        // The hub started again: the registry holds nothing, the record all.
        w.way.secret_leases.forget_all();

        start(&NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap()).await.unwrap();
        files.jobs().unwrap().unstage_by("call-1");
        kept("out of reach").await;

        assert!(w.way.outbox.take(&w.node, 1), "its machine goes away");
        for forgotten in [false, true] {
            if forgotten {
                files.forget_features(&w.node);
            }
            // Each from a hub that holds nothing yet.
            w.way.secret_leases.forget_all();
            assert_eq!(start(&w.node).await.unwrap_err(), "its machine is away: the secret lease is kept for when it is back");
            kept("a job, away").await;
            w.way.secret_leases.forget_all();
            let why = exec().await.unwrap_err();
            assert!(why.ends_with(" is away: the secret lease is kept for when it is back"), "{why}");
            kept("a run, away").await;
        }

        let (line, _sent) = w.way.outbox.line();
        files.note_features(&w.node, &[], false);
        w.way.outbox.put(&w.node, 2, line);
        let why = start(&w.node).await.unwrap_err();
        assert!(why.contains("from before jobs were given secrets"), "{why}");
        kept("a job, from before").await;
        let why = exec().await.unwrap_err();
        assert!(why.contains("from before vault secret leases"), "{why}");
        kept("a run, from before").await;
        assert_eq!(w.ops().iter().filter(|op| **op == "fetch").count(), 1, "read for its yes alone: {:?}", w.ops());

        // Back, its vault open there still: read for the job, given to the run.
        assert!(w.way.outbox.take(&w.node, 2));
        let seen = stand_in_on(&w.way, &w.node, 3, "bao-leased-value-0123");
        seen.lock().unwrap().open = true;
        start(&w.node).await.unwrap();
        assert!(w.way.secret_leases.is_sealed(&lease.lease_id), "read once its machine is there");
        let (env, value) = exec().await.unwrap();
        assert_eq!((env.as_str(), value.expose()), ("API_KEY", "bao-leased-value-0123"));
        assert_eq!(w.shown("p1").await.1, Some(SecretLeaseStatus::Used));
        w.end();
    }

    /// A lease the record ended, or past its time, is refused as that before
    /// its machine is said to be away, though the registry holds it live.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_the_record_ended_is_refused_before_its_machine_is_said_away() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("record-ended-away", &thread, &["app-key-value-0", "app-key-value-1", "app-key-value-2"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-record-ended") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        let run = IntegrationRunSpec { integration_id: "example".into(), allowed_hosts: vec!["api.example.com".into()], ..IntegrationRunSpec::default() };
        let refusals = async |lease: &LeaseAsk| {
            let started = stage_job_leases(&w.way, &thread, "call-1", std::slice::from_ref(lease), &mut json!({ "command": "env", "node": node })).await.unwrap_err();
            [started, lease_for_exec(&w.way, &thread, lease, "example", &run, &node, std::future::ready(Ok(()))).await.unwrap_err()]
        };
        for (lease, part, ended) in [(&w.leases[0], "p1", SecretLeaseStatus::Revoked), (&w.leases[1], "p2", SecretLeaseStatus::Used)] {
            for why in refusals(lease).await {
                assert!(why.contains("is away"), "live, its machine away: {why}");
            }
            let status = AskSecretLeaseStatus {
                ask: lease.ask.clone(),
                part: part.into(),
                vault_state: None,
                vault_unlocked_until: None,
                lease_id: Some(lease.lease_id.clone()),
                lease_expires_at: None,
                lease_status: Some(ended),
                verified_via: None,
            };
            secret_leases::send_status(&w.way, status).await.unwrap();
            assert_eq!(w.way.secret_leases.status(&lease.lease_id), Some(SecretLeaseStatus::Active), "the premise: ended on the record alone");
            for why in refusals(lease).await {
                assert_eq!(why, refused(LeaseRefusal::of(ended)));
            }
            assert_eq!(w.way.secret_leases.status(&lease.lease_id), Some(ended), "ended here too");
        }
        w.clock.advance(601_000);
        for why in refusals(&w.leases[2]).await {
            assert_eq!(why, refused(LeaseRefusal::Expired));
        }
        w.end();
    }

    /// A `job_start` with a lease on a machine its thread does not reach is
    /// refused by the record as one with none is, in the same words whether
    /// that machine is away, connected, from before leases or was never
    /// paired; its lease is neither held nor spent.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lease_never_tells_whether_a_machine_out_of_reach_is_connected() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::new("out-of-reach", &thread, &["app-key-value-0"]).await;
        let created = async |command: &str, args: Value| match w.way.send(w.member.clone(), None, command, args, vec![]).await.unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{command}: {other:?}"),
        };
        let node = NodeId::parse(&created("node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-out-of-reach") })).await).unwrap();
        let on = |node: &NodeId| json!({ "sandbox": null, "node": node });
        let why = w.start("c0", on(&node)).await.unwrap_err();
        assert_eq!(why, "its machine is away: the secret lease is kept for when it is back", "within its reach");

        // Its thread moved behind a sealed wall the machine does not reach.
        let vault = created("compartment.create", json!({ "name": "Clients", "sealed": true })).await;
        let client = created("project.create", json!({ "name": "Client A" })).await;
        w.way.send(w.member.clone(), None, "project.set_compartment", json!({ "project": client, "compartment": vault }), vec![]).await.unwrap();
        w.way.send(w.member.clone(), None, "thread.move", json!({ "thread": thread, "project": client }), vec![]).await.unwrap();

        let refused = async |call: &str, node: &NodeId| {
            let why = w.start(call, on(node)).await.unwrap_err();
            assert!(!w.holds(), "{call}: held for no job");
            assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "{call}: nothing spent");
            let bare = json!({ "thread": thread, "command": "env", "node": node });
            let without = w.hub.tools.run_for_socket(&thread, false, "job.start", bare, format!("{call}-bare")).await.1.unwrap();
            assert_eq!(why, without, "{call}: as with no lease");
            assert!(!why.contains("away") && !why.contains("from before") && !why.contains("the mac"), "{call}: {why}");
            why.replace(node.as_str(), "<node>")
        };
        let never_paired = refused("c1", &NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap()).await;
        assert_eq!(refused("c2", &node).await, never_paired, "away");
        let _seen = stand_in(&w.way, &node, "unused");
        assert_eq!(refused("c3", &node).await, never_paired, "connected");
        w.way.files().unwrap().note_features(&node, &[], false);
        assert_eq!(refused("c4", &node).await, never_paired, "connected, from before");
        w.end();
    }

    /// A vault kept on a machine that is away is said to be away, never from
    /// before leases, and no credential is sent for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_vault_on_a_machine_away_is_never_said_to_need_an_update() {
        let w = Opened::new("vault-away", "unused").await;
        let files = w.way.files().unwrap().clone();
        let host = vault_host(&w.way, &VaultScope::of("openbao", None)).await.unwrap();
        assert!(files_for(&w.way, &host).is_ok());
        assert!(w.way.outbox.take(&w.node, 1), "its machine goes away");
        for forgotten in [false, true] {
            if forgotten {
                files.forget_features(&w.node);
            }
            let why = files_for(&w.way, &host).err().unwrap();
            assert!(why.ends_with(" is away"), "forgotten {forgotten}: {why}");
            let refused = w.unlock_part("p1", "s.late-token").await.unwrap_err().to_string();
            assert!(refused.contains("is away") && !refused.contains("from before"), "forgotten {forgotten}: {refused}");
        }
        let (line, _sent) = w.way.outbox.line();
        files.note_features(&w.node, &[], false);
        w.way.outbox.put(&w.node, 2, line);
        let why = files_for(&w.way, &host).err().unwrap();
        assert!(why.contains("from before vault secret leases"), "{why}");
        assert!(!w.seen.lock().unwrap().credentials.contains(&"s.late-token".to_owned()), "its credential was never sent");
        w.end();
    }

    /// An item never read, its vault's machine away, ends the unlock opened
    /// for it: the vault is not left shown open until its time runs out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_item_not_read_from_a_machine_away_leaves_no_unlock_behind() {
        for forgotten in [false, true] {
            let w = Opened::new(&format!("vault-fetch-away-{forgotten}"), "unused").await;
            let (vault, now) = (VaultScope::of("openbao", None), w.clock.now());
            let binding = LeaseBinding {
                lease_id: "slse_never_read".into(),
                ask: w.ask.clone(),
                part: "p1".into(),
                thread: w.thread.clone(),
                vault: vault.clone(),
                item_name: "secret/app#api_key".into(),
                item_ref: None,
                target_host: "api.example.com".into(),
                env: Some("API_KEY".into()),
                expires_at: now + 600_000,
            };
            assert!(w.way.secret_leases.is_open(&vault, now), "the premise");
            assert!(w.way.outbox.take(&w.node, 1), "its machine goes away");
            if forgotten {
                w.way.files().unwrap().forget_features(&w.node);
            }
            let why = fetch(&w.way, &binding).await.err().unwrap();
            assert!(why.ends_with(" is away"), "forgotten {forgotten}: {why}");
            assert!(!w.way.secret_leases.is_open(&vault, now), "forgotten {forgotten}: its unlock is over");
            assert!(!w.ops().contains(&"fetch"), "{:?}", w.ops());
            w.end();
        }
    }

    /// `integration_exec` given a lease for a machine that is away says so,
    /// whatever is known of the machine still, and the lease is kept; one
    /// connected from before integrations is said to be that.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_run_with_a_lease_on_a_machine_away_keeps_the_lease() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let w = Lent::to("exec-away", &thread, "api.github.com", &["app-key-value-0"]).await;
        let paired = w.way.send(w.member.clone(), None, "node.pair", json!({ "name": "the mac", "public_key": crate::keys::digest("ni-w4-exec-away") }), vec![]).await.unwrap();
        let Output::Created { row } = paired.output else { panic!() };
        let node = NodeId::parse(&row.id).unwrap();
        for (name, args) in [
            ("thread.set_target", json!({ "thread": thread, "target": format!("node:{node}") })),
            ("integration.connect", json!({ "integration_id": "github", "default_node": node })),
            ("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" })),
        ] {
            w.way.send(w.member.clone(), None, name, args, vec![]).await.unwrap();
        }
        let files = w.way.files().unwrap().clone();
        let refused = async || {
            let lease = json!({ "ask": w.leases[0].ask, "lease_id": w.leases[0].lease_id });
            let why = super::super::exec(&w.way, &thread, &json!({ "integration": "github", "args": ["pr", "list"], "secret_lease": lease })).await.unwrap_err();
            assert_eq!(w.statuses().await, vec![Some(SecretLeaseStatus::Active)], "nothing spent: {why}");
            why
        };
        let away = |why: String| assert!(why.ends_with(" is away: the secret lease is kept for when it is back"), "{why}");
        // Never heard of since the hub started, then gone, then forgotten.
        away(refused().await);
        let seen = stand_in(&w.way, &node, "unused");
        assert!(w.way.outbox.take(&node, 1), "its machine goes away");
        away(refused().await);
        files.forget_features(&node);
        away(refused().await);

        let (line, _sent) = w.way.outbox.line();
        files.note_features(&node, &[], false);
        w.way.outbox.put(&node, 2, line);
        let why = refused().await;
        assert!(why.contains("from before integrations run for other machines"), "{why}");
        assert!(seen.lock().unwrap().ops.is_empty(), "nothing was sent to it");
        w.end();
    }

    /// `#62999`: the card's own variable, else the run's.
    #[test]
    fn a_lease_is_given_as_the_variable_its_card_showed() {
        for (card, run, given) in [(Some("A_KEY"), None, Some("A_KEY")), (Some("A_KEY"), Some("A_KEY"), Some("A_KEY")), (Some("A_KEY"), Some("a_key"), None), (Some("A_KEY"), Some("B_KEY"), None), (None, Some("B_KEY"), Some("B_KEY")), (None, None, None)] {
            assert_eq!(leased_as(card, run, "none named").ok().as_deref(), given, "{card:?} {run:?}");
        }
    }

    #[test]
    fn a_leases_host_is_matched_without_its_port() {
        assert_eq!(bare_host("api.cloudflare.com:443"), "api.cloudflare.com");
        assert_eq!(bare_host("api.cloudflare.com"), "api.cloudflare.com");
        assert_eq!(bare_host("api.cloudflare.com:evil"), "api.cloudflare.com:evil", "matched by nothing");
        assert_eq!(bare_host("::1"), "::1");
    }

    /// A lease finds its vault, and the machine that keeps it, past another
    /// integration's connection or profile that does not read, and never past
    /// its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lease_finds_its_vault_past_another_integrations_rows() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("vault-host-past", &["openbao", "docker"]).await;
        let found = async || vault_host(&w.hub.way, &VaultScope::of("openbao", None)).await.map(|host| (host.profile.map(|p| p.slug), host.node));
        let kept = Ok((Some("work".to_owned()), w.node.clone()));
        assert_eq!(found().await, kept, "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES] {
            assert_eq!(w.spoiled(table, "docker", found()).await, kept, "another's {table}");
            assert!(w.spoiled(table, "openbao", found()).await.is_err(), "its own {table}");
        }
        w.end().await;
    }
}
