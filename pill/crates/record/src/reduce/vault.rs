//! The vault's policies (VC-1): who may use each vaulted card without
//! being asked each time, kept on the workspace (`Workspace::vault_policies`)
//! and set by the owner alone (`secret.set_policy`), but for the one an
//! agent-made secret starts with, which the hub gives it
//! (`hub.vault_policy_first`). What is kept in the vault itself
//! (`secret.save`, `secret.store`, `secret.delete`) and what it is used for
//! (`secret.intake_link`, `secret.totp_code`, `secret.card_fill`) are the
//! hub's, which holds the key store: the record never takes them.

use pill_proto::vault::VaultPolicy;
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, no, Ctx, R};

/// Who may set a vault policy is told this.
pub(crate) const OWNER_ONLY: &str = "only the workspace's owner sets who may use a vaulted card";

fn owner_only(ctx: &Ctx) -> R<()> {
    let Actor::Member { member } = &ctx.actor else {
        return no(Rejected::not_allowed(OWNER_ONLY));
    };
    match ctx.get::<Member>(member.as_str())? {
        Some(row) if !row.revoked && row.role == MemberRole::Owner => Ok(()),
        _ => no(Rejected::not_allowed(OWNER_ONLY)),
    }
}

/// `secret.set_policy`: the whole policy of one secret, replacing the one
/// kept. A policy that grants nothing (every grant asks each time, no
/// channel approves, projects told) is let go: the default needs no row.
/// A synced login's is kept even so (VS-1R2): with no row, its source's
/// default (`blanket`) is what it has, so `ask_each_time` said of it alone
/// is a narrowing kept, whatever its source's default is now or later.
/// `clear` lets any go (an item gone, or back to its source's default).
pub(crate) fn set_policy(ctx: &mut Ctx, a: &VaultPolicy) -> R<Output> {
    owner_only(ctx)?;
    a.check().or_else(|why| no(Rejected::invalid(why)))?;
    let mut policy = a.clone();
    policy.settings_token = None;
    policy.secret = policy.secret.trim().to_owned();
    for project in policy.projects.keys() {
        if ctx.get::<Project>(project.as_str())?.is_none() {
            return no(Rejected::not_found(RowRef::new(RowKind::Project, project.as_str())));
        }
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = row.vault_policies.clone();
    let plain = policy.clear || (policy.is_plain() && !pill_proto::vault::synced_name(&policy.secret));
    row.vault_policies.retain(|kept| kept.secret != policy.secret);
    if !plain {
        row.vault_policies.push(policy.clone());
        row.vault_policies.sort_by(|a, b| a.secret.cmp(&b.secret));
    }
    if row.vault_policies == before {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultPolicySet, ctx::row_ref(&row), json!({ "secret": policy.secret, "cleared": plain }));
    Ok(Output::Done)
}

/// `hub.vault_policy_first` (AVW-1): the policy a login or a TOTP key an
/// agent just made starts with, told by the hub, which holds the key store
/// and knows it is new. It takes the place of any left under the name by a
/// secret gone before it; what the owner sets after is his, and a new
/// version of the secret never comes here. The hub tells it before the
/// secret is there to be used or have a word of the owner's; with `clear`,
/// it lets go of one left under a name with no secret.
pub(crate) fn policy_first(ctx: &mut Ctx, a: &VaultPolicy) -> R<Output> {
    a.check().or_else(|why| no(Rejected::invalid(why)))?;
    if a.clear && a.is_plain() && !pill_proto::vault::synced_name(&a.secret) {
        let name = a.secret.trim();
        let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
        let before = row.vault_policies.len();
        row.vault_policies.retain(|kept| kept.secret != name);
        if row.vault_policies.len() == before {
            return Ok(Output::Skipped { reason: "there is none to let go".into() });
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::VaultPolicySet, ctx::row_ref(&row), json!({ "secret": name, "cleared": true }));
        return Ok(Output::Done);
    }
    if a.clear || a.is_plain() || a.channels_may_approve || pill_proto::vault::synced_name(&a.secret) {
        return no(Rejected::invalid("a first policy grants whoever made the secret, and nothing more"));
    }
    for project in a.projects.keys() {
        if ctx.get::<Project>(project.as_str())?.is_none() {
            return no(Rejected::not_found(RowRef::new(RowKind::Project, project.as_str())));
        }
    }
    let mut policy = a.clone();
    policy.settings_token = None;
    policy.secret = policy.secret.trim().to_owned();
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    row.vault_policies.retain(|kept| kept.secret != policy.secret);
    row.vault_policies.push(policy.clone());
    row.vault_policies.sort_by(|a, b| a.secret.cmp(&b.secret));
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultPolicySet, ctx::row_ref(&row), json!({ "secret": policy.secret, "cleared": false }));
    Ok(Output::Done)
}

// ------------------------------------- password manager sync (VS-1)

/// Who may change a vault source is told this.
pub(crate) const SOURCES_OWNER_ONLY: &str = "only the workspace's owner connects, changes or disconnects a password manager";

fn sources_owner_only(ctx: &Ctx) -> R<()> {
    owner_only(ctx).or_else(|_| no(Rejected::not_allowed(SOURCES_OWNER_ONLY)))
}

/// Each machine of a pool is a paired node of the owner's that is no
/// cloud sandbox nor an Agent-Managed server.
fn pool_checked(ctx: &Ctx, pool: &[NodeId]) -> R<()> {
    for node in pool {
        match ctx.get::<Node>(node.as_str())? {
            Some(row) if row.is_machine() => {}
            Some(_) => return no(Rejected::invalid(format!("{node} is no machine of the owner's: a source syncs only on the owner's own machines"))),
            None => return no(Rejected::not_found(RowRef::new(RowKind::Node, node.as_str()))),
        }
    }
    Ok(())
}

/// `vault.source_add`: a password manager connected, under the id the hub
/// gave it; its credential already taken out by the hub.
pub(crate) fn source_add(ctx: &mut Ctx, a: &pill_proto::vault::VaultSourceAdd) -> R<Output> {
    use pill_proto::vault::*;
    sources_owner_only(ctx)?;
    let Some(id) = a.id.clone() else {
        return no(Rejected::invalid("a source's id is the hub's: send `vault.source_add` to the hub"));
    };
    let source = VaultSource {
        id,
        provider: a.provider,
        label: a.label.trim().to_owned(),
        mode: a.mode,
        direction: a.direction,
        schedule: a.schedule,
        locality: a.locality,
        machine_pool: a.machine_pool.clone(),
        scope: a.scope.clone(),
        default_policy: a.default_policy,
        paused: false,
        has_credential: a.has_credential,
        settings: a.settings.clone(),
        node_settings: a.node_settings.clone(),
        reach: 0,
        created_at: ctx.now,
        status: VaultSourceStatus { next_pull_at: a.schedule.next_after(None, ctx.now), ..Default::default() },
    };
    source.check().or_else(|why| no(Rejected::invalid(why)))?;
    pool_checked(ctx, &source.machine_pool)?;
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.vault_sources.iter().any(|kept| kept.id == source.id) {
        return no(Rejected::invalid(format!("a source is kept under `{}` already", source.id)));
    }
    if row.vault_sources.len() >= VAULT_SOURCES_MOST {
        return no(Rejected::invalid(format!("at most {VAULT_SOURCES_MOST} password manager sources")));
    }
    let id = source.id.clone();
    row.vault_sources.push(source);
    row.vault_sources.sort_by(|a, b| a.id.cmp(&b.id));
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultSourceChanged, ctx::row_ref(&row), json!({ "id": id, "change": "added" }));
    Ok(Output::VaultSourceKept { id })
}

/// `vault.source_update`: each field given replaces the one kept.
pub(crate) fn source_update(ctx: &mut Ctx, a: &pill_proto::vault::VaultSourceUpdate) -> R<Output> {
    use pill_proto::vault::{SyncSchedule, retry_backoff_ms};
    sources_owner_only(ctx)?;
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let Some(at) = row.vault_sources.iter().position(|kept| kept.id == a.id.trim()) else {
        return no(Rejected::invalid(format!("no source is kept under `{}`", a.id.trim())));
    };
    let before = row.vault_sources[at].clone();
    let mut source = before.clone();
    if let Some(label) = &a.label {
        source.label = label.trim().to_owned();
    }
    if let Some(mode) = a.mode {
        source.mode = mode;
    }
    if let Some(direction) = a.direction {
        source.direction = direction;
    }
    if let Some(schedule) = a.schedule {
        source.schedule = schedule;
    }
    if let Some(locality) = a.locality {
        source.locality = locality;
    }
    if let Some(pool) = &a.machine_pool {
        source.machine_pool = pool.clone();
    }
    if let Some(scope) = &a.scope {
        source.scope = scope.clone();
    }
    if let Some(policy) = a.default_policy {
        source.default_policy = policy;
    }
    if let Some(paused) = a.paused {
        source.paused = paused;
    }
    if let Some(has) = a.has_credential {
        source.has_credential = has;
    }
    if let Some(settings) = &a.settings {
        source.settings = settings.clone();
    }
    if let Some(node_settings) = &a.node_settings {
        source.node_settings = node_settings.clone();
    }
    // A change to how it reaches its manager may mend what halted it, or what
    // it was backing off from: it is tried again at its next slot (VS-1 P1-2),
    // its last error, and whose it is, told until a sync says otherwise. A new
    // credential is one.
    // Its name, schedule, default policy, pause or direction mends nothing: a
    // pull is what halts it, whichever way its edits go, and the hub sets the
    // direction itself beside a rename.
    let mends = a.has_credential == Some(true)
        || source.mode != before.mode
        || source.locality != before.locality
        || source.machine_pool != before.machine_pool
        || source.scope != before.scope
        || source.settings != before.settings
        || source.node_settings != before.node_settings;
    // Counted, halted or not: a run still out on it as it was may yet halt it.
    if mends {
        source.reach = source.reach.saturating_add(1);
    }
    if mends && (source.status.halted || source.status.consecutive_failures > 0) {
        source.status.halted = false;
        source.status.consecutive_failures = 0;
        source.status.next_pull_at = source.schedule.next_after(None, ctx.now);
    } else if source.schedule != before.schedule {
        // One backing off is tried again as that ends, whatever its schedule;
        // a manual one never by itself.
        let status = &source.status;
        let retry = status.last_error_at.filter(|_| status.consecutive_failures > 0 && source.schedule != SyncSchedule::Manual).map(|at| at + retry_backoff_ms(status.consecutive_failures));
        source.status.next_pull_at = retry.or_else(|| source.schedule.next_after(status.last_pull_at, ctx.now));
    }
    source.check().or_else(|why| no(Rejected::invalid(why)))?;
    if a.machine_pool.is_some() {
        pool_checked(ctx, &source.machine_pool)?;
    }
    if source == before {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    let id = source.id.clone();
    row.vault_sources[at] = source;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultSourceChanged, ctx::row_ref(&row), json!({ "id": id, "change": "updated" }));
    Ok(Output::VaultSourceKept { id })
}

/// `vault.source_delete`: the source's row goes first (the hub lets go of its
/// credential, items and write-backs once this is recorded).
pub(crate) fn source_delete(ctx: &mut Ctx, a: &pill_proto::vault::VaultSourceDelete) -> R<Output> {
    sources_owner_only(ctx)?;
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = row.vault_sources.len();
    row.vault_sources.retain(|kept| kept.id != a.id.trim());
    if row.vault_sources.len() == before {
        return Ok(Output::Skipped { reason: format!("no source is kept under `{}`", a.id.trim()) });
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultSourceChanged, ctx::row_ref(&row), json!({ "id": a.id.trim(), "change": "deleted" }));
    Ok(Output::VaultSourceDeleted { id: a.id.trim().to_owned(), items_dropped: 0 })
}

/// `hub.vault_source_status`: the hub notes how a source's sync stands.
/// A source let go meanwhile is skipped, and so is a status judged on where
/// the source synced (`if_locality`) once the owner has moved it, or on how it
/// reached its manager (`if_reach`) once that has changed.
pub(crate) fn source_status(ctx: &mut Ctx, a: &pill_proto::vault::VaultSourceStatusSet) -> R<Output> {
    if a.status.last_error_code.as_deref().is_some_and(|code| !pill_proto::vault::error_code_ok(code)) {
        return no(Rejected::invalid("an error code is `[a-z0-9_]`, 1 to 40"));
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let Some(source) = row.vault_sources.iter_mut().find(|kept| kept.id == a.id) else {
        return Ok(Output::Skipped { reason: "no such source".into() });
    };
    if a.if_locality.is_some_and(|judged| judged != source.locality) {
        return Ok(Output::Skipped { reason: "the source has been moved since".into() });
    }
    if a.if_reach.is_some_and(|judged| judged != source.reach) {
        return Ok(Output::Skipped { reason: "how the source reaches its manager has been changed since".into() });
    }
    let mut status = a.status.clone();
    // Whose error it is goes with the error.
    if status.last_error_code.is_none() {
        status.last_error_source = None;
    }
    if source.status == status {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    source.status = status;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultSourceChanged, ctx::row_ref(&row), json!({ "id": a.id, "change": "status" }));
    Ok(Output::Done)
}

// ------------------------------------------------ Vault password (VP-1)

/// `hub.vault_lock`: the hub notes whether a Vault password is on, and
/// whether a link may unlock an item from a channel.
pub(crate) fn lock_set(ctx: &mut Ctx, a: &pill_proto::vault::VaultLockSettings) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.vault_lock == *a {
        return Ok(Output::Skipped { reason: "it is that already".into() });
    }
    row.vault_lock = a.clone();
    ctx.put(&mut row)?;
    ctx.emit(EventKind::VaultLockSet, ctx::row_ref(&row), json!({ "enabled": a.enabled, "channels_may_unlock": a.channels_may_unlock }));
    Ok(Output::Done)
}
