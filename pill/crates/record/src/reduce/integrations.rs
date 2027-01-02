//! Integrations' connections, named profiles, places' access, Allow once
//! grants and access requests (`integration.*`, `hub.integration_*`;
//! `architecture/integrations` §4), and the move of Git accounts to their
//! forge's integration (§4.5).
//!
//! The record keeps who may use what, never a credential: a profile names
//! the account it signs in as and the machine that keeps its sign-in. What
//! a place or a thread may use is `pill_proto::resolve_integration_access`
//! over these rows ([`resolve_access`] reads them from a store).
//!
//! A Git account moves once (`hub.integration_migrate_git`): its profile
//! takes an id made from the account's, so a second run finds it, live or
//! removed since, and changes nothing. Until the Git screen is retired, a
//! moved account changed or checked there is mirrored onto its profile, and
//! one removed there takes its profile with it.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::OptionalExtension;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, not_allowed, Ctx, R};
use crate::schema;
use crate::{SqliteStore, StoreError};

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped { reason: reason.into() })
}

fn created<T: ctx::Stored>(row: &T) -> Output {
    Output::Created { row: ctx::row_ref(row) }
}

fn integration_ok(id: &str) -> R<String> {
    integration_id_check(id).or_else(invalid)
}

/// A machine that may keep a sign-in: paired, not revoked, and a machine of
/// its own (a sandbox's node keeps none).
fn node_ok(ctx: &Ctx, node: &NodeId) -> R<()> {
    match ctx.get::<Node>(node.as_str())? {
        Some(row) if row.revoked => invalid(format!("the machine {node} is revoked")),
        Some(row) if row.sandbox.is_some() => invalid(format!("{node} runs in a sandbox: a sign-in is kept on a machine of its own")),
        Some(row) if row.agent_managed.is_some() => invalid(format!("{node} is an Agent-Managed server: a sign-in is kept on a machine of the workspace's own")),
        Some(_) => Ok(()),
        None => invalid(format!("no machine {node}")),
    }
}

/// A way in (`local`, `remote`): a short lowercase word.
fn way_ok(way: Option<&str>) -> R<Option<String>> {
    let Some(way) = way.map(str::trim).filter(|w| !w.is_empty()) else {
        return Ok(None);
    };
    if way.len() > 32 || !way.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_')) {
        return invalid(format!("`{way}` is no way in: a short lowercase word such as `local` or `remote`"));
    }
    Ok(Some(way.to_owned()))
}

fn host_ok(host: Option<&str>) -> R<Option<String>> {
    let Some(host) = host.map(str::trim).filter(|h| !h.is_empty()) else {
        return Ok(None);
    };
    if host.contains(char::is_whitespace) || host.contains('@') || host.len() > 253 {
        return invalid("a profile's server is a name such as `github.com` or an https address, with no login in it");
    }
    Ok(Some(host.to_owned()))
}

/// A place that may be given an integration: Personal & Home, or a
/// project that is there and not archived.
fn place_ok(ctx: &Ctx, place: &IntegrationPlace) -> R<()> {
    if let Some(project) = place.project() {
        match ctx.get::<Project>(project.as_str())? {
            Some(row) if row.state == ProjectState::Archived => return invalid(format!("{} is archived", row.name)),
            Some(_) => {}
            None => return invalid(format!("no project {project}")),
        }
    }
    Ok(())
}

fn connection_of(ctx: &Ctx, integration_id: &str) -> R<Option<IntegrationConnectionRow>> {
    Ok(ctx
        .list::<IntegrationConnectionRow>("integration_id = ?", &[Sql::Text(integration_id.to_owned())])?
        .into_iter()
        .next())
}

fn need_connection(ctx: &Ctx, integration_id: &str) -> R<IntegrationConnectionRow> {
    match connection_of(ctx, integration_id)? {
        Some(row) => Ok(row),
        None => invalid(format!("{integration_id} is not connected: connect it first")),
    }
}

/// Refused unless the connection's manifest offers `tier` (none kept: any).
fn offered_ok(conn: &IntegrationConnectionRow, tier: CapabilityTier) -> R<()> {
    if tier_offered(&conn.capability_tiers, tier) {
        return Ok(());
    }
    invalid(format!(
        "{} offers only {}: {} is not one of its levels",
        conn.integration_id,
        format_offered_tiers(&conn.capability_tiers),
        tier.as_str()
    ))
}

fn profiles_of(ctx: &Ctx, integration_id: &str) -> R<Vec<IntegrationProfileRow>> {
    let mut rows = ctx.list::<IntegrationProfileRow>("integration_id = ?", &[Sql::Text(integration_id.to_owned())])?;
    rows.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    Ok(rows)
}

fn policies_of(ctx: &Ctx, integration_id: &str) -> R<Vec<IntegrationAccessPolicy>> {
    ctx.list::<IntegrationAccessPolicy>("integration_id = ?", &[Sql::Text(integration_id.to_owned())])
}

fn grants_of(ctx: &Ctx, integration_id: &str) -> R<Vec<IntegrationThreadGrant>> {
    ctx.list::<IntegrationThreadGrant>("integration_id = ?", &[Sql::Text(integration_id.to_owned())])
}

fn profile_of(ctx: &Ctx, integration_id: &str, profile: &IntegrationProfileId) -> R<IntegrationProfileRow> {
    match ctx.get::<IntegrationProfileRow>(profile.as_str())? {
        Some(row) if row.integration_id == integration_id => Ok(row),
        _ => invalid(format!("no profile {profile} of {integration_id}")),
    }
}

/// Whether a row ever had this key, live or removed since (a removed row
/// keeps its marker).
fn ever_kept(ctx: &Ctx, kind: RowKind, key: &str) -> R<bool> {
    let sql = format!("SELECT 1 FROM {} WHERE id = ?", schema::table(kind));
    Ok(ctx.conn.prepare_cached(&sql)?.query_row([key], |row| row.get::<_, i64>(0)).optional()?.is_some())
}

/// A slug no other live profile of the integration has.
fn free_slug(ctx: &Ctx, integration_id: &str, slug: &str, except: Option<&IntegrationProfileId>) -> R<()> {
    let params = [
        Sql::Text(integration_id.to_owned()),
        Sql::Text(slug.to_owned()),
        Sql::Text(except.map(|id| id.to_string()).unwrap_or_default()),
    ];
    if ctx.count(RowKind::IntegrationProfile, "integration_id = ? AND slug = ? AND id <> ?", &params)? > 0 {
        return invalid(format!("{integration_id} has a profile `{slug}` already"));
    }
    Ok(())
}

/// Git settings as a member gives them: only on its forge's integration,
/// and never what only the move of a Git account writes.
fn git_ok(integration_id: &str, git: &GitProfileConfig, kept: Option<&GitProfileConfig>) -> R<GitProfileConfig> {
    if git_integration_id(git.forge) != integration_id {
        return invalid(format!("Git settings for {} are not {integration_id}'s", git.forge.as_str()));
    }
    let mut git = git.clone();
    git.ssh_key_summary = git.ssh_key_summary.take().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    if git.ssh_key_summary.as_ref().is_some_and(|s| s.len() > 120 || s.contains("PRIVATE KEY")) {
        return invalid("an SSH key's summary says what the key is (`Ed25519, ends 7Qm4`), never the key");
    }
    match kept {
        Some(kept) => {
            git.legacy_git_account = kept.legacy_git_account.clone();
            git.legacy_reach = kept.legacy_reach.clone();
            git.declined_places = kept.declined_places.clone();
        }
        None if git.legacy_git_account.is_some() || git.legacy_reach.is_some() || !git.declined_places.is_empty() => {
            return invalid("only the move of a Git account names the account it was")
        }
        None => {}
    }
    Ok(git)
}

/// An open request answered no, by the record: what it asked for is gone.
fn deny_open(ctx: &mut Ctx, request: &mut IntegrationAccessRequestRow, why: &str) -> R<()> {
    request.state = IntegrationRequestState::Answered;
    request.decision = Some(IntegrationAccessDecision::Deny);
    request.answered_by = ctx.actor.member().cloned();
    request.answered_at = Some(ctx.now);
    ctx.put(request)?;
    ctx.emit(
        EventKind::IntegrationAccessResolved,
        ctx::row_ref(&*request),
        json!({ "request": request.id, "decision": IntegrationAccessDecision::Deny, "why": why, "by": ctx.actor }),
    );
    Ok(())
}

fn open_requests(ctx: &Ctx, integration_id: &str) -> R<Vec<IntegrationAccessRequestRow>> {
    ctx.list::<IntegrationAccessRequestRow>("integration_id = ? AND state = 'open'", &[Sql::Text(integration_id.to_owned())])
}

fn end_grant(ctx: &mut Ctx, grant: &IntegrationThreadGrant, why: &str) -> R<()> {
    ctx.remove(RowKind::IntegrationThreadGrant, grant.id.as_str())?;
    ctx.emit(
        EventKind::IntegrationOnceEnded,
        ctx::row_ref(grant),
        json!({ "grant": grant.id, "thread": grant.thread, "integration_id": grant.integration_id, "why": why }),
    );
    Ok(())
}

/// Keeps a place's policy, or takes it away when it gives nothing and
/// holds no runtime scope of its own: an emptied policy scoped to some
/// runtimes is kept, so the place's scope (which an Allow once there is
/// held to, and a later grant keeps) is never lost.
fn put_policy(ctx: &mut Ctx, mut policy: IntegrationAccessPolicy) -> R<()> {
    if policy.is_empty() && policy.runtime == RuntimeScope::All {
        ctx.remove(RowKind::IntegrationAccess, &policy.key())?;
    } else {
        ctx.put(&mut policy)?;
    }
    ctx.emit(
        EventKind::IntegrationAccessSet,
        RowRef::new(RowKind::IntegrationAccess, policy.key()),
        json!({
            "place": policy.place,
            "integration_id": policy.integration_id,
            "all_profiles": policy.all_profiles,
            "tier": policy.max_capability_tier,
            "profiles": policy.profiles,
            "by": ctx.actor,
        }),
    );
    Ok(())
}

fn new_policy(place: &IntegrationPlace, integration_id: &str, now: Millis) -> IntegrationAccessPolicy {
    IntegrationAccessPolicy {
        place: place.clone(),
        integration_id: integration_id.to_owned(),
        all_profiles: false,
        max_capability_tier: CapabilityTier::ReadOnly,
        profiles: Vec::new(),
        runtime: RuntimeScope::All,
        updated_at: now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    }
}

/// Gives a place a profile by name at `tier` at least, keeping what it had.
/// The member's grant (`from` none) makes a grant the move gave the
/// member's own; the move's never touches one the place has.
fn grant_named(policy: &mut IntegrationAccessPolicy, profile: &IntegrationProfileId, tier: CapabilityTier, from: Option<&GitAccountId>) -> bool {
    match policy.profiles.iter_mut().find(|g| &g.profile == profile) {
        Some(_) if from.is_some() => false,
        Some(grant) if grant.max_capability_tier >= tier => grant.from_git_account.take().is_some(),
        Some(grant) => {
            grant.max_capability_tier = tier;
            grant.from_git_account = None;
            true
        }
        None => {
            policy.profiles.push(IntegrationProfileGrant { profile: profile.clone(), max_capability_tier: tier, from_git_account: from.cloned() });
            true
        }
    }
}

// ------------------------------------------------------------ connections

pub(crate) fn connect(ctx: &mut Ctx, a: &IntegrationConnect) -> R<Output> {
    let integration_id = integration_ok(&a.integration_id)?;
    if connection_of(ctx, &integration_id)?.is_some() {
        return conflict(format!("{integration_id} is connected already"));
    }
    if let Some(node) = &a.default_node {
        node_ok(ctx, node)?;
    }
    let way = way_ok(a.way.as_deref())?;
    let mut row = IntegrationConnectionRow {
        id: ctx.id(),
        integration_id,
        tier: a.tier,
        default_node_id: a.default_node.clone(),
        way,
        vault_state: a.vault,
        enabled: a.enabled.unwrap_or(true),
        // The manifest's say until the owner gives one.
        proxy_allowed: None,
        capability_tiers: offered_tiers_normalize(&a.capability_tiers),
        created_at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationConnected,
        ctx::row_ref(&row),
        json!({ "connection": row.id, "integration_id": row.integration_id, "tier": row.tier, "default_node": row.default_node_id, "by": ctx.actor }),
    );
    Ok(created(&row))
}

/// Whether the actor is the workspace's owner: a member, not revoked,
/// whose role is `owner`. Anyone else is refused `why`.
fn owner_only(ctx: &Ctx, why: &str) -> R<()> {
    let Actor::Member { member } = &ctx.actor else {
        return not_allowed(why);
    };
    match ctx.get::<Member>(member.as_str())? {
        Some(row) if !row.revoked && row.role == MemberRole::Owner => Ok(()),
        _ => not_allowed(why),
    }
}

/// What a member other than the owner is told when it sets or clears an
/// integration's proxy say (Rulings 36 and 42).
const PROXY_OWNER_ONLY: &str = "only the workspace's owner says whether other machines may run an integration through the machine that keeps it";

pub(crate) fn update(ctx: &mut Ctx, a: &IntegrationUpdate) -> R<Output> {
    let mut row: IntegrationConnectionRow = ctx.need(a.connection.as_str())?;
    // The owner's alone, set or cleared, changed or not.
    if a.proxy_allowed.is_some() || a.clear.contains(&IntegrationConnectionField::ProxyAllowed) {
        owner_only(ctx, PROXY_OWNER_ONLY)?;
    }
    let mut changed = Vec::new();
    for field in &a.clear {
        let given = match field {
            IntegrationConnectionField::DefaultNode => a.default_node.is_some(),
            IntegrationConnectionField::Way => a.way.is_some(),
            IntegrationConnectionField::Vault => a.vault.is_some(),
            IntegrationConnectionField::ProxyAllowed => a.proxy_allowed.is_some(),
        };
        if given {
            return invalid("a field is given or cleared, never both");
        }
        let was = match field {
            IntegrationConnectionField::DefaultNode => row.default_node_id.take().is_some(),
            IntegrationConnectionField::Way => row.way.take().is_some(),
            IntegrationConnectionField::Vault => row.vault_state.take().is_some(),
            // Back to the manifest's say.
            IntegrationConnectionField::ProxyAllowed => row.proxy_allowed.take().is_some(),
        };
        if was {
            changed.push(match field {
                IntegrationConnectionField::DefaultNode => "default_node",
                IntegrationConnectionField::Way => "way",
                IntegrationConnectionField::Vault => "vault",
                IntegrationConnectionField::ProxyAllowed => "proxy_allowed",
            });
        }
    }
    if let Some(node) = a.default_node.as_ref().filter(|n| row.default_node_id.as_ref() != Some(*n)) {
        node_ok(ctx, node)?;
        row.default_node_id = Some(node.clone());
        changed.push("default_node");
    }
    if a.way.is_some() {
        let way = way_ok(a.way.as_deref())?;
        if way != row.way {
            row.way = way;
            changed.push("way");
        }
    }
    if let Some(vault) = a.vault.filter(|v| row.vault_state != Some(*v)) {
        row.vault_state = Some(vault);
        changed.push("vault");
    }
    if let Some(enabled) = a.enabled.filter(|e| *e != row.enabled) {
        row.enabled = enabled;
        changed.push("enabled");
    }
    if let Some(proxy) = a.proxy_allowed.filter(|p| row.proxy_allowed != Some(*p)) {
        row.proxy_allowed = Some(proxy);
        changed.push("proxy_allowed");
    }
    if changed.is_empty() {
        return skipped("the integration is so already");
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationUpdated,
        ctx::row_ref(&row),
        json!({ "connection": row.id, "integration_id": row.integration_id, "changed": changed, "by": ctx.actor }),
    );
    // Its machine moved (or cleared): each profile that follows it (no
    // machine of its own) and signs in (the hub's word: `reset_unchecked`)
    // kept its sign-in on the machine it leaves, so it is not checked yet
    // on the one it runs on now. A profile on a machine of its own, or one
    // whose way in signs in to nothing, is as it was.
    if changed.contains(&"default_node") && !a.reset_unchecked.is_empty() {
        for mut profile in profiles_of(ctx, &row.integration_id)?.into_iter().filter(|p| p.node_id.is_none() && a.reset_unchecked.contains(&p.id)) {
            if unchecked_again(&mut profile) {
                ctx.put(&mut profile)?;
                ctx.emit(
                    EventKind::IntegrationProfileUpdated,
                    ctx::row_ref(&profile),
                    json!({ "profile": profile.id, "integration_id": profile.integration_id, "changed": ["auth_state"], "connection": row.id, "by": ctx.actor }),
                );
            }
        }
    }
    Ok(Output::Done)
}

/// A profile moved to another machine or way in, its sign-in no longer
/// where it runs, or one whose sign-in may have been replaced unseen: not
/// checked yet ([`ProfileAuthState::Unchecked`]), with no reason kept, and
/// its run of failures and last error from before let go (its incidents are
/// kept as counted, never moved back). Whether it changed.
fn unchecked_again(row: &mut IntegrationProfileRow) -> bool {
    let changed = row.auth_state != ProfileAuthState::Unchecked || row.auth_reason.is_some() || row.health_consecutive_failures != 0 || row.last_health_error.is_some();
    row.auth_state = ProfileAuthState::Unchecked;
    row.auth_reason = None;
    row.health_consecutive_failures = 0;
    row.last_health_error = None;
    changed
}

/// The machine a forge's profile runs on (its own, else its connection's) and
/// the servers its Git token is for: what its last check passed at.
fn forge_place(row: &IntegrationProfileRow, connection_node: Option<&NodeId>) -> (Option<NodeId>, Vec<String>) {
    (row.node_id.clone().or_else(|| connection_node.cloned()), row.forge_servers())
}

/// The member's own profile, as a Git account moves onto it or lets go of it:
/// not checked yet where that took it from where it `was` ([`forge_place`]), as
/// for a move of its own ([`profile_update`]). One given the machine or the
/// server it was on already is where it was. Not another forge's (`git`), which
/// no check of its own would find good again. Whether it changed.
fn unchecked_if_moved(row: &mut IntegrationProfileRow, was: &(Option<NodeId>, Vec<String>), connection_node: Option<&NodeId>) -> bool {
    let now = forge_place(row, connection_node);
    now != *was && !(was.1.is_empty() && now.1.is_empty()) && unchecked_again(row)
}

pub(crate) fn disconnect(ctx: &mut Ctx, a: &IntegrationDisconnect) -> R<Output> {
    let row: IntegrationConnectionRow = ctx.need(a.connection.as_str())?;
    let integration_id = row.integration_id.clone();
    let profiles = profiles_of(ctx, &integration_id)?;
    for profile in &profiles {
        ctx.remove(RowKind::IntegrationProfile, profile.id.as_str())?;
    }
    let policies = policies_of(ctx, &integration_id)?;
    for policy in &policies {
        ctx.remove(RowKind::IntegrationAccess, &policy.key())?;
    }
    let grants = grants_of(ctx, &integration_id)?;
    for grant in &grants {
        end_grant(ctx, grant, "disconnected")?;
    }
    for mut request in open_requests(ctx, &integration_id)? {
        deny_open(ctx, &mut request, "disconnected")?;
    }
    ctx.remove(RowKind::IntegrationConnection, row.id.as_str())?;
    ctx.emit(
        EventKind::IntegrationDisconnected,
        ctx::row_ref(&row),
        json!({
            "connection": row.id,
            "integration_id": integration_id,
            "profiles": profiles.len(),
            "policies": policies.len(),
            "grants": grants.len(),
            "by": ctx.actor,
        }),
    );
    Ok(Output::Done)
}

// --------------------------------------------------------------- profiles

pub(crate) fn profile_add(ctx: &mut Ctx, a: &IntegrationProfileAdd) -> R<Output> {
    let integration_id = integration_ok(&a.integration_id)?;
    let conn = need_connection(ctx, &integration_id)?;
    offered_ok(&conn, a.capability_tier)?;
    let name = profile_name_check(&a.name).or_else(invalid)?;
    let slug = match &a.slug {
        Some(slug) => profile_slug_check(slug).or_else(invalid)?,
        None => {
            let slug = profile_slug_of(&name);
            if slug.is_empty() {
                return invalid("give the profile a slug (`slug`): its name has no letters or digits to make one from");
            }
            slug
        }
    };
    free_slug(ctx, &integration_id, &slug, None)?;
    if profiles_of(ctx, &integration_id)?.len() >= PROFILES_PER_INTEGRATION_MOST {
        return invalid(format!("an integration keeps at most {PROFILES_PER_INTEGRATION_MOST} profiles"));
    }
    if let Some(node) = &a.node {
        node_ok(ctx, node)?;
    }
    let git_config = match &a.git {
        Some(git) => Some(git_ok(&integration_id, git, None)?),
        None => None,
    };
    let provider = provider_ok(a.provider.as_deref())?;
    fields_ok(&a.fields)?;
    let mut row = IntegrationProfileRow {
        allow_agent_managed_nodes: false,
        id: ctx.id(),
        integration_id,
        name,
        slug,
        account_label: a.account_label.trim().to_owned(),
        host: host_ok(a.host.as_deref())?,
        node_id: a.node.clone(),
        capability_tier: a.capability_tier,
        // A way in that signs in starts unchecked (the hub's word): never
        // "Connected" until a check of it passes.
        auth_state: if a.start_unchecked { ProfileAuthState::Unchecked } else { ProfileAuthState::Ok },
        auth_reason: None,
        git_config,
        kept_by_member: Vec::new(),
        provider,
        fields: a.fields.clone(),
        last_tested_at: None,
        health_consecutive_failures: 0,
        health_incident_epoch: 0,
        health_notified_epoch: 0,
        health_incident_at: None,
        health_last_ok_at: None,
        last_health_error: None,
        created_at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationProfileAdded,
        ctx::row_ref(&row),
        json!({ "profile": row.id, "integration_id": row.integration_id, "slug": row.slug, "node": row.node_id, "tier": row.capability_tier, "by": ctx.actor }),
    );
    Ok(created(&row))
}

pub(crate) fn profile_update(ctx: &mut Ctx, a: &IntegrationProfileUpdate) -> R<Output> {
    let mut row: IntegrationProfileRow = ctx.need(a.profile.as_str())?;
    // Where it runs (its own machine, else the connection's) and the way
    // it signs in, before: a move of either is told apart from a field
    // given as it was. Its slug too, which its machine keeps its sign-in by.
    let connection_node = if a.reset_unchecked { connection_of(ctx, &row.integration_id)?.and_then(|c| c.default_node_id) } else { None };
    let (node_before, provider_before) = (row.node_id.clone().or_else(|| connection_node.clone()), row.provider.clone());
    let slug_before = row.slug.clone();
    // And the servers a forge's Git token is for: a check passed at one says
    // nothing of another.
    let servers_before = row.forge_servers();
    let mut changed = Vec::new();
    let mut kept: Vec<IntegrationProfileField> = Vec::new();
    for field in &a.clear {
        let given = match field {
            IntegrationProfileField::AccountLabel => return invalid("a profile's account is changed, never cleared"),
            IntegrationProfileField::Host => a.host.is_some(),
            IntegrationProfileField::Node => a.node.is_some(),
            IntegrationProfileField::Git => a.git.is_some(),
            IntegrationProfileField::Provider => a.provider.is_some(),
            IntegrationProfileField::Fields => a.fields.is_some(),
        };
        if given {
            return invalid("a field is given or cleared, never both");
        }
        let was = match field {
            IntegrationProfileField::AccountLabel => false,
            IntegrationProfileField::Host => row.host.take().is_some(),
            // Back to the connection's machine.
            IntegrationProfileField::Node => row.node_id.take().is_some(),
            IntegrationProfileField::Git => {
                if row.git_config.as_ref().is_some_and(|g| g.legacy_git_account.is_some()) {
                    return invalid("a profile moved from a Git account keeps its Git settings: change them instead");
                }
                row.git_config.take().is_some()
            }
            IntegrationProfileField::Provider => row.provider.take().is_some(),
            IntegrationProfileField::Fields => !std::mem::take(&mut row.fields).is_empty(),
        };
        if was {
            changed.push(field_name(*field));
            kept.push(*field);
        }
    }
    if let Some(name) = &a.name {
        let name = profile_name_check(name).or_else(invalid)?;
        if name != row.name {
            row.name = name;
            changed.push("name");
        }
    }
    if let Some(slug) = &a.slug {
        let slug = profile_slug_check(slug).or_else(invalid)?;
        if slug != row.slug {
            free_slug(ctx, &row.integration_id, &slug, Some(&row.id))?;
            row.slug = slug;
            changed.push("slug");
        }
    }
    if let Some(label) = a.account_label.as_deref().map(str::trim).filter(|l| *l != row.account_label) {
        row.account_label = label.to_owned();
        changed.push("account_label");
        kept.push(IntegrationProfileField::AccountLabel);
    }
    if a.host.is_some() {
        let host = host_ok(a.host.as_deref())?;
        if host != row.host {
            row.host = host;
            changed.push("host");
            kept.push(IntegrationProfileField::Host);
        }
    }
    if let Some(node) = a.node.as_ref().filter(|n| row.node_id.as_ref() != Some(*n)) {
        node_ok(ctx, node)?;
        row.node_id = Some(node.clone());
        changed.push("node");
        kept.push(IntegrationProfileField::Node);
    }
    if let Some(tier) = a.capability_tier {
        if let Some(conn) = connection_of(ctx, &row.integration_id)? {
            offered_ok(&conn, tier)?;
        }
    }
    let lowered = a.capability_tier.filter(|t| *t < row.capability_tier);
    if let Some(tier) = a.capability_tier.filter(|t| *t != row.capability_tier) {
        row.capability_tier = tier;
        changed.push("capability_tier");
    }
    if let Some(git) = &a.git {
        let git = git_ok(&row.integration_id, git, row.git_config.as_ref())?;
        if Some(&git) != row.git_config.as_ref() {
            row.git_config = Some(git);
            changed.push("git");
            kept.push(IntegrationProfileField::Git);
        }
    }
    if let Some(provider) = &a.provider {
        let provider = provider_ok(Some(provider))?;
        if provider != row.provider {
            row.provider = provider;
            changed.push("provider");
        }
    }
    if let Some(fields) = &a.fields {
        fields_ok(fields)?;
        if *fields != row.fields {
            row.fields = fields.clone();
            changed.push("fields");
        }
    }
    // Whether its servers attach as Agent-Managed nodes without asking:
    // the member's alone, as `integration.profile_update` is no thread's
    // tool (`settings::HUMAN_ONLY_COMMANDS`).
    if let Some(allow) = a.allow_agent_managed_nodes.filter(|allow| *allow != row.allow_agent_managed_nodes) {
        row.allow_agent_managed_nodes = allow;
        changed.push("allow_agent_managed_nodes");
    }
    // Moved to another machine, slug, way in or forge's server, where its way
    // signs in (the hub's word: `reset_unchecked`): its sign-in is not where
    // it runs now, so it is not checked yet, never said to be signed in until
    // a check of it passes.
    let moved = row.node_id.clone().or(connection_node) != node_before || row.provider != provider_before || row.slug != slug_before || row.forge_servers() != servers_before;
    if a.reset_unchecked && moved && unchecked_again(&mut row) {
        changed.push("auth_state");
    }
    if changed.is_empty() {
        return skipped("the profile is so already");
    }
    // On a profile moved from a Git account, what the member changes is
    // theirs: the Git screen never writes it again.
    if row.git_config.as_ref().is_some_and(|g| g.legacy_git_account.is_some()) {
        for field in kept {
            if !row.kept_by_member.contains(&field) {
                row.kept_by_member.push(field);
            }
        }
        row.kept_by_member.sort();
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationProfileUpdated,
        ctx::row_ref(&row),
        json!({ "profile": row.id, "integration_id": row.integration_id, "changed": changed, "by": ctx.actor }),
    );
    if let Some(tier) = lowered {
        clamp_to(ctx, &row, tier)?;
    }
    Ok(Output::Done)
}

fn field_name(field: IntegrationProfileField) -> &'static str {
    match field {
        IntegrationProfileField::AccountLabel => "account_label",
        IntegrationProfileField::Host => "host",
        IntegrationProfileField::Node => "node",
        IntegrationProfileField::Git => "git",
        IntegrationProfileField::Provider => "provider",
        IntegrationProfileField::Fields => "fields",
    }
}

/// A profile's way in: a provider's id, or none.
fn provider_ok(provider: Option<&str>) -> R<Option<String>> {
    match provider.map(str::trim).filter(|p| !p.is_empty()) {
        None => Ok(None),
        Some(provider) => {
            profile_provider_check(provider).or_else(invalid)?;
            Ok(Some(provider.to_owned()))
        }
    }
}

/// A profile's non-secret values (`#11767`): checked whole on the server,
/// whatever a screen sent; a control character (`\r`, `\n` too) is refused.
fn fields_ok(fields: &BTreeMap<String, String>) -> R<()> {
    profile_field_check(fields).or_else(invalid)
}

/// A profile lowered to `tier`: every place's limit of it, every open
/// request for it and every Allow once of it is held to the new tier at
/// once, so none says more than the profile can (locked UX 7.2: "Lowering
/// applies at once").
fn clamp_to(ctx: &mut Ctx, profile: &IntegrationProfileRow, tier: CapabilityTier) -> R<()> {
    for mut policy in policies_of(ctx, &profile.integration_id)? {
        let mut lowered = false;
        for grant in policy.profiles.iter_mut().filter(|g| g.profile == profile.id && g.max_capability_tier > tier) {
            grant.max_capability_tier = tier;
            lowered = true;
        }
        if lowered {
            put_policy(ctx, policy)?;
        }
    }
    for mut request in open_requests(ctx, &profile.integration_id)? {
        if request.profile.as_ref() == Some(&profile.id) && request.requested_tier > tier {
            request.requested_tier = tier;
            ctx.put(&mut request)?;
        }
    }
    for mut grant in grants_of(ctx, &profile.integration_id)? {
        if grant.profile.as_ref() == Some(&profile.id) && grant.max_capability_tier > tier {
            grant.max_capability_tier = tier;
            ctx.put(&mut grant)?;
        }
    }
    Ok(())
}

/// Removes a profile with every grant of it: by name in a place's policy,
/// and Allow once; its open requests are answered no.
fn remove_profile(ctx: &mut Ctx, row: &IntegrationProfileRow, why: &str) -> R<()> {
    for mut policy in policies_of(ctx, &row.integration_id)? {
        let before = policy.profiles.len();
        policy.profiles.retain(|g| g.profile != row.id);
        if policy.profiles.len() != before {
            put_policy(ctx, policy)?;
        }
    }
    for grant in grants_of(ctx, &row.integration_id)? {
        if grant.profile.as_ref() == Some(&row.id) {
            end_grant(ctx, &grant, why)?;
        }
    }
    for mut request in open_requests(ctx, &row.integration_id)? {
        if request.profile.as_ref() == Some(&row.id) {
            deny_open(ctx, &mut request, why)?;
        }
    }
    ctx.remove(RowKind::IntegrationProfile, row.id.as_str())?;
    ctx.emit(
        EventKind::IntegrationProfileRemoved,
        ctx::row_ref(row),
        json!({ "profile": row.id, "integration_id": row.integration_id, "slug": row.slug, "why": why, "by": ctx.actor }),
    );
    Ok(())
}

pub(crate) fn profile_remove(ctx: &mut Ctx, a: &IntegrationProfileRemove) -> R<Output> {
    let row: IntegrationProfileRow = ctx.need(a.profile.as_str())?;
    remove_profile(ctx, &row, "removed")?;
    Ok(Output::Done)
}

pub(crate) fn profile_checked(ctx: &mut Ctx, a: &IntegrationProfileChecked) -> R<Output> {
    let mut row: IntegrationProfileRow = ctx.need(a.profile.as_str())?;
    // Only a mark of the incident told to the owner's assistant: never past
    // the incident it is at, never back.
    if let Some(told) = a.notified_epoch {
        let told = told.min(row.health_incident_epoch);
        if told <= row.health_notified_epoch {
            return skipped("that incident was told already");
        }
        row.health_notified_epoch = told;
        ctx.put(&mut row)?;
        return Ok(Output::Done);
    }
    // Moved while it was checked: what was found is of the place it left,
    // so where it runs now stays not checked. Compared here, in the write
    // itself: a move between the check's last read and this is seen too.
    if let Some(at) = &a.checked_at {
        if !at.holds(&IntegrationCheckedAt::of(connection_of(ctx, &row.integration_id)?.as_ref(), &row)) {
            return skipped("it moved to another machine, slug, way in or server while it was checked");
        }
    }
    // Tested since it began: an answer never given is not news of a sign-in
    // made and checked after it was asked for.
    if a.last_tested.is_some_and(|last| row.last_tested_at.unwrap_or(0) != last) {
        return skipped("it was checked again since");
    }
    let passed = a.auth_state == ProfileAuthState::Ok;
    let unchecked = a.auth_state == ProfileAuthState::Unchecked;
    let label = a.account_label.as_deref().map(str::trim).filter(|label| (passed || unchecked) && *label != row.account_label).map(str::to_owned);
    let reason = a.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(health_words);
    // Not known any more, with nothing found of it: no check failed, so none
    // is counted and no incident is opened. (One not checked for a reason, a
    // permission macOS has not asked for, is a finding, kept as any below.)
    if unchecked && reason.is_none() {
        let named = label.is_some();
        if let Some(label) = label {
            row.account_label = label;
        }
        if !unchecked_again(&mut row) && !named {
            return skipped("it was not checked yet already");
        }
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::IntegrationProfileChecked,
            ctx::row_ref(&row),
            json!({ "profile": row.id, "auth_state": row.auth_state, "reason": row.auth_reason, "failures": row.health_consecutive_failures, "incident": row.health_incident_epoch }),
        );
        return Ok(Output::Done);
    }
    let found = health_found(&row, a.auth_state, a.transient);
    // Each check is when it was last tested (Wave B), even one that finds
    // it as it was; the same check at the same moment changes nothing but
    // an ask raised since it was found good, which a pass answers.
    if label.is_none() && row.auth_state == found.auth_state && row.auth_reason == found.reason(&row, reason.as_ref()) && row.last_tested_at == Some(ctx.now) && row.health_consecutive_failures == found.failures {
        if passed && super::ask::integration_profile_healthy(ctx, &row)? {
            return Ok(Output::Done);
        }
        return skipped("it was found so already");
    }
    if let Some(label) = label {
        row.account_label = label;
    }
    let before = row.auth_state;
    // A profile from before this was kept, good at its last check with no
    // failure since, is stamped found good once, at that check.
    if row.health_last_ok_at.is_none() && before == ProfileAuthState::Ok && row.last_tested_at.is_some() && row.health_consecutive_failures == 0 {
        row.health_last_ok_at = row.last_tested_at;
    }
    // Found good by a check before: one being set up (added, and failing
    // its first tests, transient ones included, while the member signs it
    // in) opens no incident.
    let was_good = row.health_last_ok_at.is_some();
    row.auth_reason = found.reason(&row, reason.as_ref());
    row.auth_state = found.auth_state;
    row.health_consecutive_failures = found.failures;
    row.last_tested_at = Some(ctx.now);
    if passed {
        row.health_last_ok_at = Some(ctx.now);
    }
    // Cleared by a check that passed alone: a first transient failure,
    // which leaves the state as it was, keeps why it failed.
    row.last_health_error = match a.auth_state {
        ProfileAuthState::Ok => None,
        found => reason.clone().or_else(|| Some(found.as_str().to_owned())),
    };
    // A new incident: broken now, where it was good, not checked yet, or
    // broken another way; never for one no check has found good yet. The
    // member's own sign-out opens none to tell: it is told as told already.
    if row.auth_state.unhealthy() && row.auth_state != before && was_good {
        row.health_incident_epoch = row.health_incident_epoch.saturating_add(1);
        row.health_incident_at = Some(ctx.now);
        if a.quiet {
            row.health_notified_epoch = row.health_incident_epoch;
        }
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationProfileChecked,
        ctx::row_ref(&row),
        json!({ "profile": row.id, "auth_state": row.auth_state, "reason": row.auth_reason, "failures": row.health_consecutive_failures, "incident": row.health_incident_epoch }),
    );
    // Found good: each open sign-in ask for it is answered by itself, one
    // raised while it was good already included.
    if passed {
        super::ask::integration_profile_healthy(ctx, &row)?;
    }
    Ok(Output::Done)
}

/// Short words of why a check did not pass, kept on the row: one line, at
/// most [`HEALTH_WORDS_MOST`] characters.
pub(crate) const HEALTH_WORDS_MOST: usize = 300;

fn health_words(reason: &str) -> String {
    let line: String = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= HEALTH_WORDS_MOST {
        return line;
    }
    let mut cut: String = line.chars().take(HEALTH_WORDS_MOST - 1).collect();
    cut.push('…');
    cut
}

/// What a check makes of a profile: its state, and its failures in a row.
struct HealthFound {
    auth_state: ProfileAuthState,
    failures: u32,
    /// The state is left as it was (a first transient failure): so is its
    /// reason.
    kept: bool,
}

impl HealthFound {
    fn reason(&self, row: &IntegrationProfileRow, given: Option<&String>) -> Option<String> {
        if self.kept {
            row.auth_reason.clone()
        } else if self.auth_state == ProfileAuthState::Ok {
            None
        } else {
            given.cloned()
        }
    }
}

/// A check's finding, as the row takes it: a pass clears the failures in a
/// row; a confirmed failure counts and is kept as found; a transient one
/// counts, leaves the state as it was the first time, and is `unreachable`
/// from the second on (never `expired`).
fn health_found(row: &IntegrationProfileRow, found: ProfileAuthState, transient: bool) -> HealthFound {
    if found == ProfileAuthState::Ok {
        return HealthFound { auth_state: ProfileAuthState::Ok, failures: 0, kept: false };
    }
    let failures = row.health_consecutive_failures.saturating_add(1);
    if !transient {
        return HealthFound { auth_state: found, failures, kept: false };
    }
    // Broken another way already (signed out, a permission, a program), or
    // never checked yet (`unchecked`, itm_01MA7KBN3MNKNZXSTJW38FBPSA Review 2
    // P2-A): a passing outage says nothing new of it. An unchecked profile
    // never turns `unreachable`, which is usable and reads as connected.
    if (row.auth_state.unhealthy() && row.auth_state != ProfileAuthState::Unreachable) || row.auth_state == ProfileAuthState::Unchecked {
        return HealthFound { auth_state: row.auth_state, failures, kept: true };
    }
    if failures >= TRANSIENT_FAILURES_UNREACHABLE {
        HealthFound { auth_state: ProfileAuthState::Unreachable, failures, kept: false }
    } else {
        HealthFound { auth_state: row.auth_state, failures, kept: true }
    }
}

/// Transient failures in a row that make a profile `unreachable`.
pub const TRANSIENT_FAILURES_UNREACHABLE: u32 = 2;

/// Why a profile is used by nobody now, said as it stands: never "signed
/// out" for a program not installed or a machine's permission. A thread in
/// an Isolated VM (`in_vm`) is named no test: it is refused one.
fn unusable_words(row: &IntegrationProfileRow, in_vm: bool) -> String {
    match row.auth_state {
        ProfileAuthState::MissingBinary => format!("{} is not installed on its machine: the member installs it in Settings", row.name),
        ProfileAuthState::PermissionRevoked => format!("{} is missing a permission on its machine: the member allows it again in Settings", row.name),
        ProfileAuthState::Locked => format!("{} is locked{UNLOCKED_IN_INBOX}", row.name),
        // Its check found a permission macOS has not asked for. No test has
        // macOS ask: only the member's press in its setup does.
        ProfileAuthState::Unchecked if row.auth_reason.as_deref().is_some_and(|reason| reason.contains(integrations_exec::LOCAL_PERMISSION_NOT_ASKED)) => {
            format!("{} needs a permission macOS has not asked for yet: the member chooses Allow access in its setup in Settings, then Allow on that Mac's screen (a test never has macOS ask)", row.name)
        }
        // A new profile that signs in starts here until a check of it passes
        // (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`): one test is all it needs.
        ProfileAuthState::Unchecked if in_vm => format!("{} is not checked yet: the member runs Test connection in Settings", row.name),
        ProfileAuthState::Unchecked => format!("{} is not checked yet: run Test connection in Settings, or `integration_profile_test`", row.name),
        state => format!("{} is not signed in ({}): the member signs it in again in Settings", row.name, state.as_str()),
    }
}

// ----------------------------------------------------------------- access

/// A runtime scope as kept: each node it adds to `before` paired, not
/// revoked and a machine of its own (a sandbox is reached by `sandboxes`).
fn runtime_ok(ctx: &Ctx, runtime: &RuntimeScope, before: &RuntimeScope) -> R<RuntimeScope> {
    let nodes = |scope: &RuntimeScope| match scope {
        RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes }, .. } => nodes.clone(),
        _ => Vec::new(),
    };
    let had = nodes(before);
    let mut seen = Vec::new();
    for node in nodes(runtime) {
        if seen.contains(&node) {
            continue;
        }
        if !had.contains(&node) {
            node_ok(ctx, &node)?;
        }
        seen.push(node);
    }
    Ok(match runtime {
        RuntimeScope::Scoped { nodes: NodeScope::Specific { .. }, sandboxes, vms } => {
            RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: seen }, sandboxes: *sandboxes, vms: *vms }
        }
        // Every node, sandbox and VM is everywhere: kept as `All`, the one
        // scope a thread on an unknown runtime passes.
        RuntimeScope::Scoped { nodes: NodeScope::All, sandboxes: true, vms: true } => RuntimeScope::All,
        other => other.clone(),
    })
}

pub(crate) fn set_access(ctx: &mut Ctx, a: &IntegrationSetAccess) -> R<Output> {
    let integration_id = integration_ok(&a.integration_id)?;
    let conn = need_connection(ctx, &integration_id)?;
    place_ok(ctx, &a.place)?;
    if a.all_profiles {
        offered_ok(&conn, a.max_capability_tier)?;
    }
    let key = integration_access_key(&a.place, &integration_id);
    let kept = ctx.get::<IntegrationAccessPolicy>(&key)?;
    let mut named: Vec<IntegrationProfileGrant> = Vec::new();
    for grant in &a.profiles {
        if named.iter().any(|g| g.profile == grant.profile) {
            return invalid(format!("{} is named twice", grant.profile));
        }
        let profile = profile_of(ctx, &integration_id, &grant.profile)?;
        offered_ok(&conn, grant.max_capability_tier)?;
        if grant.max_capability_tier > profile.capability_tier {
            return invalid(format!(
                "{} is {}: a place is never given it past its own tier",
                profile.name,
                profile.capability_tier.as_str()
            ));
        }
        // A grant the move gave, sent back as it is, stays the move's; any
        // other is the member's.
        let from = kept
            .as_ref()
            .and_then(|k| k.named(&grant.profile))
            .filter(|had| had.max_capability_tier == grant.max_capability_tier)
            .and_then(|had| had.from_git_account.clone());
        named.push(IntegrationProfileGrant { profile: grant.profile.clone(), max_capability_tier: grant.max_capability_tier, from_git_account: from });
    }
    let mut policy = kept.clone().unwrap_or_else(|| new_policy(&a.place, &integration_id, ctx.now));
    if let Some(runtime) = &a.runtime {
        policy.runtime = runtime_ok(ctx, runtime, &policy.runtime)?;
    }
    policy.all_profiles = a.all_profiles;
    policy.max_capability_tier = if a.all_profiles { a.max_capability_tier } else { CapabilityTier::ReadOnly };
    policy.profiles = named;
    let same = match &kept {
        Some(kept) => {
            kept.all_profiles == policy.all_profiles
                && kept.max_capability_tier == policy.max_capability_tier
                && kept.profiles == policy.profiles
                && kept.runtime == policy.runtime
        }
        // Nothing kept: nothing to keep, unless a scope is given.
        None => policy.is_empty() && policy.runtime == RuntimeScope::All,
    };
    if same {
        return skipped("the place's access is so already");
    }
    // A moved account's profile the member took away here, the move's
    // grant or the member's own, is never given back by the Git screen;
    // one the member gives again is theirs.
    let before: Vec<IntegrationProfileGrant> = kept.map(|k| k.profiles).unwrap_or_default();
    for grant in &before {
        if policy.named(&grant.profile).is_none() {
            decline(ctx, &grant.profile, &a.place, true)?;
        }
    }
    for grant in &policy.profiles {
        decline(ctx, &grant.profile, &a.place, false)?;
    }
    put_policy(ctx, policy)?;
    Ok(Output::Done)
}

/// Marks (or, `declined` false, unmarks) a place a moved profile's grant
/// was taken from.
fn decline(ctx: &mut Ctx, profile: &IntegrationProfileId, place: &IntegrationPlace, declined: bool) -> R<()> {
    let Some(mut row) = ctx.get::<IntegrationProfileRow>(profile.as_str())? else {
        return Ok(());
    };
    let Some(git) = row.git_config.as_mut().filter(|g| g.legacy_git_account.is_some()) else {
        return Ok(());
    };
    let has = git.declined_places.contains(place);
    match (declined, has) {
        (true, false) => git.declined_places.push(place.clone()),
        (false, true) => git.declined_places.retain(|p| p != place),
        _ => return Ok(()),
    }
    ctx.put(&mut row)
}

pub(crate) fn revoke_once(ctx: &mut Ctx, a: &IntegrationRevokeOnce) -> R<Output> {
    let grant: IntegrationThreadGrant = ctx.need(a.grant.as_str())?;
    end_grant(ctx, &grant, "revoked")?;
    Ok(Output::Done)
}

/// Whether a thread is there and not archived: what an Allow once grant
/// lasts while.
fn thread_live(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    Ok(ctx.get::<Thread>(thread.as_str())?.is_some_and(|t| t.state != ThreadState::Archived))
}

pub(crate) fn grants_expire(ctx: &mut Ctx, _a: &IntegrationGrantsExpire) -> R<Output> {
    let mut ended = 0;
    for grant in ctx.list::<IntegrationThreadGrant>("1", &[])? {
        let why = if grant.expires_at <= ctx.now {
            "expired"
        } else if !thread_live(ctx, &grant.thread)? {
            "thread_ended"
        } else {
            continue;
        };
        end_grant(ctx, &grant, why)?;
        ended += 1;
    }
    if ended == 0 {
        return skipped("no Allow once grant is due to end");
    }
    Ok(Output::Done)
}

/// The rows the record holds for one integration, as a resolving view
/// reads them.
struct Held {
    connections: Vec<IntegrationConnectionRow>,
    profiles: Vec<IntegrationProfileRow>,
    policies: Vec<IntegrationAccessPolicy>,
    grants: Vec<IntegrationThreadGrant>,
}

impl Held {
    fn view(&self) -> IntegrationAccessView<'_> {
        IntegrationAccessView { connections: &self.connections, profiles: &self.profiles, policies: &self.policies, thread_grants: &self.grants }
    }
}

fn held(ctx: &Ctx, integration_id: &str) -> R<Held> {
    Ok(Held {
        connections: connection_of(ctx, integration_id)?.into_iter().collect(),
        profiles: profiles_of(ctx, integration_id)?,
        policies: policies_of(ctx, integration_id)?,
        grants: grants_of(ctx, integration_id)?,
    })
}

/// What a thread that may not ask for an integration is told: a contact's
/// conversation, work across a sealed wall, and work in more than one
/// project are all told this, before anything of an integration is looked
/// at, so the answer says nothing of what is connected.
pub const ACCESS_REQUEST_REFUSED: &str = "this thread's work cannot ask for an integration: ask from a thread of the one project, or of Personal & Home, that would use it";

/// Reads a row by its key: a command's own [`Ctx`] (what it wrote so far
/// included) or a store. [`runtime_of`] and [`known_runtime`] are written
/// once over it, for the record's commands and the hub's reads alike.
pub(crate) trait FindRow {
    type Error;
    fn find_row<T: ctx::Stored>(&self, key: &str) -> Result<Option<T>, Self::Error>;
}

impl FindRow for Ctx<'_> {
    type Error = ctx::Stop;
    fn find_row<T: ctx::Stored>(&self, key: &str) -> R<Option<T>> {
        self.get(key)
    }
}

impl FindRow for SqliteStore {
    type Error = StoreError;
    fn find_row<T: ctx::Stored>(&self, key: &str) -> Result<Option<T>, StoreError> {
        self.find(key)
    }
}

/// The machine whose Isolated VM a thread runs in, if it runs in one: its
/// own target's, else, with none of its own, the one it inherits from its
/// role, its project or the workspace, as the hub places it
/// (`pill_proto::targets::effective_for_bound`). A contact's conversation
/// runs only where its contact is set to (`contact_pin`), whatever its row
/// or the workspace names.
pub(crate) fn vm_host<L: FindRow>(look: &L, thread: &Thread) -> Result<Option<NodeId>, L::Error> {
    use pill_proto::targets::{contact_pin, effective_for_bound, Bound, ExecTarget};
    let vm = |target: Option<ExecTarget>| match target {
        Some(ExecTarget::Vm { node }) => Some(node),
        _ => None,
    };
    if let Some(pin) = contact_pin(thread.assistant.as_ref(), thread.runs_at.as_ref()) {
        return Ok(vm(pin));
    }
    if thread.target.is_some() {
        return Ok(vm(thread.target.clone()));
    }
    let role = match &thread.role {
        Some(role) => look.find_row::<Role>(role.as_str())?.and_then(|row| row.target),
        None => None,
    };
    let project = match &thread.project {
        Some(project) => look.find_row::<Project>(project.as_str())?.and_then(|row| row.target),
        None => None,
    };
    let workspace = look.find_row::<Workspace>(WORKSPACE_KEY)?.and_then(|row| row.default_target);
    let lives_in = match &thread.node {
        Some(node) => look.find_row::<Node>(node.as_str())?.and_then(|row| row.sandbox),
        None => None,
    };
    let bound = match (&thread.node, &thread.sandbox_provider) {
        (Some(node), _) => Some(Bound::Node { node, sandbox: lives_in.as_ref() }),
        (None, Some(provider)) => Some(Bound::Sandbox { provider }),
        (None, None) => None,
    };
    Ok(vm(effective_for_bound(None, role.as_ref(), project.as_ref(), workspace.as_ref(), bound)))
}

/// Where a thread runs, as far as the record says: the provider whose
/// cloud sandbox its running turn was placed in
/// (`Thread::turn_sandbox_provider`), fixed for that turn whatever its
/// target becomes meanwhile (a turn that retargets itself to `vm:<node>`
/// never takes that VM's scope before its next turn, as the hub's
/// `hub_skills::turn_runtime` holds it too); else the Isolated VM its running
/// turn was placed in (`Thread::turn_in_vm`), fixed the same, or its last one
/// was, until the next is placed (`containment::left_in_vm`); else, for a helper
/// its parent's harness runs in that parent's, that one, whatever node its row
/// names and whatever it is set to run in since (`containment::helps_in_vm`);
/// else one on the node its target names, its own or the one it inherits
/// ([`vm_host`]: never read as that node itself); else the node it is on (a sandbox's node is that
/// sandbox, [`known_runtime`]); else the sandbox provider its target names,
/// or the node. A turn the hub said runs on no machine
/// (`containment::runs_off_machines`) is only ever in the provider's sandbox it
/// was placed in: with none kept, no target it is set to since says where it
/// runs. One in a VM on no machine known has none. A thread on none of these (a sandbox not
/// chosen yet among several, or no turn running in one) has no runtime: a no.
/// The one copy:
/// the hub's `access_policy::runtime_of` is this.
pub fn runtime_of(store: &SqliteStore, thread: &Thread) -> Result<Option<EffectiveRuntime>, StoreError> {
    runtime_by(store, thread, true)
}

/// [`runtime_of`] by `thread`'s own row alone, never whom it helps: for a turn
/// of its own the hub is about to place, which no parent's harness runs.
pub fn runtime_of_its_own(store: &SqliteStore, thread: &Thread) -> Result<Option<EffectiveRuntime>, StoreError> {
    runtime_by(store, thread, false)
}

/// The runtime as the record knows it, or none: a node paired and not
/// revoked, a sandbox provider the workspace has. A node that runs in a
/// provider's sandbox (`Node::sandbox`) is no machine of its own: it is
/// that provider's sandbox, held to `sandboxes`, never to `nodes`; and no
/// VM runs on one. A VM's host is a machine paired and not revoked. The
/// one copy: the hub's `access_policy::known_runtime` is this.
pub fn known_runtime(store: &SqliteStore, runtime: &EffectiveRuntime) -> Result<Option<EffectiveRuntime>, StoreError> {
    known_by(store, runtime)
}

/// [`runtime_of`], over any [`FindRow`]; without `helped`,
/// [`runtime_of_its_own`].
fn runtime_by<L: FindRow>(look: &L, thread: &Thread, helped: bool) -> Result<Option<EffectiveRuntime>, L::Error> {
    use super::containment::HelpsInVm;
    use pill_proto::targets::ExecTarget;
    // The sandbox the running turn was placed in, whatever chose it
    // (`sandbox:auto`, a chain, or a target it inherits): fixed for the
    // turn, gone when it ends. First, so a target changed mid-turn (a
    // thread may retarget itself) never changes the scope it runs under.
    let turn_sandbox = thread.turn_sandbox_provider.as_ref().filter(|_| thread.turn_in_sandbox && thread.node.is_none());
    // So too the Isolated VM it was placed in: its host is the machine the
    // turn runs on, never the one a target changed since names. And past that
    // turn, for what may be left of it there, until the next is placed: a
    // helper's own row may name another machine than that VM's
    // (`Thread::turn_vm_host`).
    let in_vm = thread.turn_in_vm || super::containment::left_in_vm(thread);
    let set = vm_host(look, thread)?;
    let placed = if in_vm { thread.placed_vm_host(set.clone()) } else { None };
    if in_vm && placed.is_none() {
        return Ok(None);
    }
    // Nor is one the hub said runs on no machine, in a sandbox nothing it is
    // set to allows now (a sandbox's own turn, its thread set to run on a
    // machine since), ever on the machine, or in the VM, its row or its target
    // names; nor in the sandbox its target names now, which may be another
    // provider's: which it runs in is not known, so it has no runtime.
    let off_machines = !in_vm && super::containment::runs_off_machines(thread);
    // Whom it helps says where it runs now before its target does: that one is
    // its next turn's, and may be set to another machine's VM as this one runs.
    let vm = match placed {
        None if helped && !off_machines && turn_sandbox.is_none() => match super::containment::helps_in_vm_by(look, thread)? {
            HelpsInVm::No => set,
            HelpsInVm::On(host) => Some(host),
            HelpsInVm::Unknown => return Ok(None),
        },
        None => set,
        placed => placed,
    };
    let (vm, node) = if off_machines { (None, None) } else { (vm, thread.node.as_ref()) };
    let said = match (turn_sandbox, vm, node, &thread.target) {
        (Some(provider), _, _, _) => EffectiveRuntime::Sandbox { provider: provider.clone() },
        (None, Some(host_node), _, _) => EffectiveRuntime::Vm { host_node },
        (None, None, Some(node), _) => EffectiveRuntime::Node { node: node.clone() },
        (None, None, None, Some(ExecTarget::Sandbox { provider })) if !off_machines => EffectiveRuntime::Sandbox { provider: provider.clone() },
        (None, None, None, Some(ExecTarget::Node { node })) if !off_machines => EffectiveRuntime::Node { node: node.clone() },
        _ => return Ok(None),
    };
    known_by(look, &said)
}

/// [`known_runtime`], over any [`FindRow`].
fn known_by<L: FindRow>(look: &L, runtime: &EffectiveRuntime) -> Result<Option<EffectiveRuntime>, L::Error> {
    let node = |id: &NodeId| -> Result<Option<Node>, L::Error> { Ok(look.find_row::<Node>(id.as_str())?.filter(|row| !row.revoked)) };
    let provider_known = |provider: &SandboxProviderId| -> Result<bool, L::Error> {
        Ok(look.find_row::<Workspace>(WORKSPACE_KEY)?.is_some_and(|workspace| workspace.sandbox_providers.iter().any(|p| &p.id == provider)))
    };
    Ok(match runtime {
        EffectiveRuntime::Node { node: id } => match node(id)? {
            // An Agent-Managed server is its own trust tier: reached only
            // by what is named for it (`AccessPolicy::runtime_allows`).
            Some(row) if row.agent_managed.is_some() => Some(EffectiveRuntime::AgentManaged { node: id.clone() }),
            Some(row) => match row.sandbox {
                Some(provider) => provider_known(&provider)?.then_some(EffectiveRuntime::Sandbox { provider }),
                None => Some(runtime.clone()),
            },
            None => None,
        },
        // Said as one already: only while it still is.
        EffectiveRuntime::AgentManaged { node: id } => node(id)?.filter(|row| row.agent_managed.is_some()).map(|_| runtime.clone()),
        // No VM of Pill's runs on an Agent-Managed server.
        EffectiveRuntime::Vm { host_node } => node(host_node)?.filter(|row| row.sandbox.is_none() && row.agent_managed.is_none()).map(|_| runtime.clone()),
        EffectiveRuntime::Sandbox { provider } => provider_known(provider)?.then(|| runtime.clone()),
    })
}

/// What a thread a place's runtime scope does not hold is told: where the
/// integration may run in that place, and that the member changes it.
fn runs_only(ctx: &Ctx, integration_id: &str, place: &IntegrationPlace, scope: &RuntimeScope, unknown: bool) -> R<String> {
    let place_name = match place.project() {
        Some(project) => ctx.get::<Project>(project.as_str())?.map_or_else(|| project.to_string(), |p| p.name),
        None => "Personal & Home".to_owned(),
    };
    let mut wheres: Vec<String> = Vec::new();
    if let RuntimeScope::Scoped { nodes, sandboxes, vms } = scope {
        match nodes {
            NodeScope::None => {}
            NodeScope::All => wheres.push("on the member's machines".to_owned()),
            NodeScope::Specific { nodes } => {
                let mut names = Vec::new();
                for id in nodes {
                    names.push(ctx.get::<Node>(id.as_str())?.map_or_else(|| id.to_string(), |n| n.name));
                }
                wheres.push(format!("on {}", names.join(", ")));
            }
        }
        if *sandboxes {
            wheres.push("in a sandbox".to_owned());
        }
        if *vms {
            wheres.push("in an Isolated VM".to_owned());
        }
    }
    let said = if wheres.is_empty() { format!("{integration_id} may run nowhere in {place_name}") } else { format!("{integration_id} runs only {} in {place_name}", wheres.join(" or ")) };
    let here = if unknown { ", and where this thread runs is not known" } else { ", not where this thread runs" };
    Ok(format!("{said}{here}: the member changes where it may run in Settings"))
}

/// The one place a thread's work asks for: refused alike for a contact's
/// conversation, a straddler, and work in two projects.
fn asking_place(ctx: &Ctx, thread: &Thread) -> R<(Reaching, IntegrationPlace)> {
    if thread.contact_conversation() {
        return not_allowed(ACCESS_REQUEST_REFUSED);
    }
    let work = super::reach::reaching(ctx, thread)?;
    if super::setting::straddles(&work) {
        return not_allowed(ACCESS_REQUEST_REFUSED);
    }
    let mut places = IntegrationPlace::of_work(&work);
    if places.len() != 1 {
        return not_allowed(ACCESS_REQUEST_REFUSED);
    }
    let place = places.remove(0);
    Ok((work, place))
}

/// Whether `asker` (`thread`'s work, in `place`, where it runs) holds
/// `profile` (none: the whole integration) at `tier` or above already.
/// Held to the place's runtime scope as the resolver holds it
/// ([`IntegrationWork::runs_within`]).
#[allow(clippy::too_many_arguments)]
fn already_given(
    held: &Held,
    asker: &IntegrationWork<'_>,
    thread: &Thread,
    place: &IntegrationPlace,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    tier: CapabilityTier,
    now: Millis,
) -> bool {
    if let Some(id) = profile {
        return resolve_integration_access(&held.view(), asker, integration_id, Some(id), now).is_some_and(|got| got.capability_tier >= tier);
    }
    // Every tier below is held to what the integration offers, as the
    // resolver holds it: a legacy grant past them gives no more.
    let offered = held.connections.first().map_or(&[][..], |c| c.capability_tiers.as_slice());
    let policy = held.policies.iter().find(|p| &p.place == place);
    if !asker.runs_within(policy.map_or(&RuntimeScope::All, |p| &p.runtime)) {
        return false;
    }
    // The whole integration's grant, at what tier.
    let whole = policy
        .filter(|p| p.all_profiles)
        .map(|p| p.max_capability_tier)
        .into_iter()
        .chain(held.grants.iter().filter(|g| g.holds_for(&thread.id, place, now) && g.profile.is_none()).map(|g| g.max_capability_tier))
        .max();
    let Some(whole) = whole.and_then(|w| clamp_to_offered(offered, w)).filter(|w| *w >= tier) else {
        return false;
    };
    // Used through a profile signed in that it holds at `tier`: a profile
    // signed out, expired, locked, unchecked or without its permission
    // gives nothing, so it never makes the whole "given already".
    held.profiles.is_empty()
        || held.profiles.iter().any(|p| p.auth_state.usable() && clamp_to_offered(offered, whole.min(p.capability_tier)).is_some_and(|t| t >= tier))
}

pub(crate) fn request_access(ctx: &mut Ctx, a: &IntegrationRequestAccess) -> R<Output> {
    let thread: Thread = ctx.need(a.thread.as_str())?;
    // Who asks comes first: nothing below tells a thread that may not ask
    // what is connected.
    let (work, place) = asking_place(ctx, &thread)?;
    if thread.state == ThreadState::Archived {
        return invalid("an archived thread asks for nothing");
    }
    let integration_id = integration_ok(&a.integration_id)?;
    let Some(connection) = connection_of(ctx, &integration_id)? else {
        return invalid(format!("{integration_id} is not connected: suggest connecting it instead"));
    };
    // What a grant cannot fix is said, not asked of the member.
    if !connection.enabled {
        return invalid(format!("{integration_id} is switched off: the member turns it on in Settings"));
    }
    if connection.vault_state.is_some_and(|vault| !vault.open_at(ctx.now)) {
        return invalid(format!("{integration_id} is locked{UNLOCKED_IN_INBOX}"));
    }
    let reason = a.reason.trim().to_owned();
    if reason.chars().count() > ACCESS_REASON_MOST {
        return invalid(format!("a reason is at most {ACCESS_REASON_MOST} characters"));
    }
    // Never past what the integration offers: held down to an offered
    // level, never lifted to one.
    let offered = connection.capability_tiers.clone();
    let unoffered = |tier: CapabilityTier| {
        format!("{integration_id} offers only {}: {} is below every one of them", format_offered_tiers(&offered), tier.as_str())
    };
    let Some(requested) = clamp_to_offered(&offered, a.requested_tier) else {
        return invalid(unoffered(a.requested_tier));
    };
    let held = held(ctx, &integration_id)?;
    let (profile, all_profiles, tier) = match (&a.profile, a.all_profiles) {
        (Some(_), true) => return invalid("ask for one profile or the whole integration (`all_profiles`), not both"),
        (Some(id), false) => {
            let row = profile_of(ctx, &integration_id, id)?;
            if !row.auth_state.usable() {
                return invalid(unusable_words(&row, super::targets::caller_in_vm(ctx, &thread)?));
            }
            // Never past the profile's own: held to it before it is asked.
            (Some(id.clone()), false, requested.min(row.capability_tier))
        }
        // The whole integration: never past the highest of its profiles
        // signed in. One with profiles, none of them signed in, is said:
        // no grant signs one in.
        (None, _) => {
            if !held.profiles.is_empty() && !held.profiles.iter().any(|p| p.auth_state.usable()) {
                return invalid(format!("no profile of {integration_id} is signed in: the member signs one in again in Settings"));
            }
            let top = held.profiles.iter().filter(|p| p.auth_state.usable()).map(|p| p.capability_tier).max();
            (None, true, top.map_or(requested, |top| requested.min(top)))
        }
    };
    // Held to the profile's own, it is checked again: a profile below
    // every offered level is given nothing.
    let Some(tier) = clamp_to_offered(&offered, tier) else {
        return invalid(unoffered(tier));
    };
    // Where the asker runs, read from the record as the hub reads it. A
    // place whose runtime scope does not hold it is said, not asked: no
    // answer to a card lets it run there (an Allow once is held to the
    // scope too); the member changes where it may run in Settings.
    let runtime = runtime_by(&*ctx, &thread, true)?;
    let asker = IntegrationWork::thread(&work, &thread, runtime.as_ref());
    let scope = held.policies.iter().find(|p| p.place == place).map_or(RuntimeScope::All, |p| p.runtime.clone());
    if !asker.runs_within(&scope) {
        return invalid(runs_only(ctx, &integration_id, &place, &scope, runtime.is_none())?);
    }
    // Already given: nothing to ask.
    if already_given(&held, &asker, &thread, &place, &integration_id, profile.as_ref(), tier, ctx.now) {
        return skipped("the thread can use it so already");
    }
    let asked = ctx.list::<IntegrationAccessRequestRow>(
        "thread = ? AND integration_id = ? AND state = 'open'",
        &[Sql::Text(thread.id.to_string()), Sql::Text(integration_id.clone())],
    )?;
    if asked.iter().any(|r| r.profile == profile && r.all_profiles == all_profiles && r.requested_tier >= tier) {
        return skipped("the thread asked for it already");
    }
    let mut row = IntegrationAccessRequestRow {
        id: ctx.id(),
        thread: thread.id.clone(),
        place,
        integration_id,
        profile,
        all_profiles,
        requested_tier: tier,
        asked_tier: a.requested_tier,
        reason,
        blocking: a.blocking,
        state: IntegrationRequestState::Open,
        decision: None,
        answered_by: None,
        answered_at: None,
        grant: None,
        created_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::IntegrationAccessRequested,
        ctx::row_ref(&row),
        json!({
            "request": row.id,
            "thread": row.thread,
            "place": row.place,
            "integration_id": row.integration_id,
            "profile": row.profile,
            "all_profiles": row.all_profiles,
            "tier": row.requested_tier,
            "asked_tier": row.asked_tier,
            "blocking": row.blocking,
        }),
    );
    Ok(created(&row))
}

/// An owner's integration setup step (`integration.install`, a profile's
/// secrets, his own plugins) is the hub's to run on his machines, never
/// the record's to apply: a thread's call is asked of the member
/// (`setting::by_thread`), and his yes is run by the hub as him
/// (`pill_proto::hub_runs_integration_setup`). Reaching here, nothing is
/// done.
pub(crate) fn setup_step_is_the_hubs(command: &Command) -> R<Output> {
    invalid(format!("`{}` is run by the hub on the owner's machine, never applied by the record", command.name()))
}

/// Who answers an access request: the member himself, or the owner's own
/// assistant thread acting for the owner (`ask::owners_assistant_caller`),
/// held to what it sees: a request from a thread, or for a place, across a
/// sealed wall from it reads as one not there. Any other caller is refused.
fn access_answerer(ctx: &Ctx, request: &IntegrationRequestId) -> R<Option<MemberId>> {
    match &ctx.actor {
        Actor::Member { member } => Ok(Some(member.clone())),
        Actor::Thread { thread } => {
            let Some(owner) = super::ask::owners_assistant_caller(ctx.conn, &ctx.actor)? else {
                return not_allowed(super::ask::owners_say_refused("integration.resolve_access_request"));
            };
            let unseen = || ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::IntegrationAccessRequest, request.as_str()) });
            let Some(row) = ctx.get::<IntegrationAccessRequestRow>(request.as_str())? else { return unseen() };
            let Some(by) = ctx.get::<Thread>(thread.as_str())? else { return unseen() };
            let viewer = super::sight::Viewer::thread(ctx, &by)?;
            let place_seen = match &row.place {
                IntegrationPlace::Home => viewer.sees_unowned(ctx)?,
                IntegrationPlace::Project { project } => viewer.sees_project(ctx, project)?,
            };
            if !place_seen || !viewer.sees_thread_id(ctx, &row.thread)? {
                return unseen();
            }
            // Never its own request: what the owner's assistant asked for
            // itself is the member's to give.
            if &row.thread == thread {
                return not_allowed("a request the owner's assistant made itself is the member's to answer, in the app");
            }
            Ok(Some(owner))
        }
        _ => ctx::no(Rejected::MembersOnly { command: "integration.resolve_access_request".into() }),
    }
}

/// The member's Not now on a Connect card (`integration.suggest_dismiss`):
/// the integrations it offers are kept on its thread, each once and the
/// latest last, so no card offers them there again. A note on the row alone:
/// nothing is written in the conversation, and no turn starts.
pub(crate) fn suggest_dismiss(ctx: &mut Ctx, a: &IntegrationSuggestDismiss) -> R<Output> {
    ctx.member("integration.suggest_dismiss")?;
    if a.integrations.is_empty() || a.integrations.len() > SUGGESTIONS_DISMISSED_MOST {
        return invalid(format!("Not now names 1 to {SUGGESTIONS_DISMISSED_MOST} integrations"));
    }
    let mut named: Vec<String> = Vec::new();
    for id in &a.integrations {
        // A built-in by either of its ids, as the catalog keeps it.
        let said = id.trim().to_ascii_lowercase();
        let id = integration_ok(said.strip_prefix("dev.pill.").unwrap_or(&said))?;
        if !named.contains(&id) {
            named.push(id);
        }
    }
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    named.retain(|id| !row.suggestions_dismissed.contains(id));
    if named.is_empty() {
        return skipped("said already in this thread");
    }
    row.suggestions_dismissed.extend(named.iter().cloned());
    let past = row.suggestions_dismissed.len().saturating_sub(SUGGESTIONS_DISMISSED_MOST);
    row.suggestions_dismissed.drain(..past);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::ThreadSuggestionsDismissed, ctx::row_ref(&row), json!({ "integrations": named }));
    Ok(Output::Done)
}

pub(crate) fn resolve_access_request(ctx: &mut Ctx, a: &IntegrationResolveAccessRequest) -> R<Output> {
    let by = access_answerer(ctx, &a.request)?;
    let mut request: IntegrationAccessRequestRow = ctx.need(a.request.as_str())?;
    if request.state == IntegrationRequestState::Answered {
        return conflict("the request is answered already");
    }
    // What is granted is never past the profile's own tier now: it may
    // have been lowered since the thread asked.
    let mut tier = request.requested_tier;
    let mut offered: Vec<CapabilityTier> = Vec::new();
    if a.decision != IntegrationAccessDecision::Deny {
        let Some(conn) = connection_of(ctx, &request.integration_id)? else {
            return conflict(format!("{} is no longer connected", request.integration_id));
        };
        offered = conn.capability_tiers;
        // Never past what the integration offers, before and after the
        // profile's own: held down, never lifted.
        let unoffered = |tier: CapabilityTier| {
            format!("{} offers only {}: {} is below every one of them", request.integration_id, format_offered_tiers(&offered), tier.as_str())
        };
        let Some(within) = clamp_to_offered(&offered, tier) else {
            return conflict(unoffered(tier));
        };
        tier = within;
        if let Some(profile) = &request.profile {
            match ctx.get::<IntegrationProfileRow>(profile.as_str())? {
                Some(row) => tier = tier.min(row.capability_tier),
                None => return conflict("the profile asked for is gone"),
            }
        }
        let Some(within) = clamp_to_offered(&offered, tier) else {
            return conflict(unoffered(tier));
        };
        tier = within;
        place_ok(ctx, &request.place).or_else(|_| conflict("the project asked for is gone or archived"))?;
        // Other machines and sandboxes turned back on with the answer
        // (`#26009`): the owner's alone, as `integration.update`'s is.
        if a.enable_proxy {
            owner_only(ctx, PROXY_OWNER_ONLY)?;
        }
    } else if a.enable_proxy {
        return invalid("other machines are turned on with a grant or an Allow once, never with a deny");
    }
    if a.enable_proxy && a.decision != IntegrationAccessDecision::Deny {
        if let Some(mut conn) = connection_of(ctx, &request.integration_id)?.filter(|c| c.proxy_allowed != Some(true)) {
            let previous = conn.proxy_allowed;
            conn.proxy_allowed = Some(true);
            ctx.put(&mut conn)?;
            ctx.emit(
                EventKind::IntegrationUpdated,
                ctx::row_ref(&conn),
                json!({ "connection": conn.id, "integration_id": conn.integration_id, "changed": ["proxy_allowed"], "by": ctx.actor, "request": request.id }),
            );
            ctx.emit(
                EventKind::SettingChanged,
                ctx::row_ref(&conn),
                json!({
                    "command": "integration.resolve_access_request",
                    "by": ctx.actor,
                    "request": request.id,
                    "thread": request.thread,
                    "changed": [{ "connection": conn.id, "integration_id": conn.integration_id, "previous_proxy_allowed": previous, "undo": { "command": "integration.update", "connection": conn.id, "proxy_allowed": false } }],
                    "ask": null,
                }),
            );
        }
    }
    match a.decision {
        IntegrationAccessDecision::GrantToProject => {
            let key = integration_access_key(&request.place, &request.integration_id);
            let mut policy = ctx.get::<IntegrationAccessPolicy>(&key)?.unwrap_or_else(|| new_policy(&request.place, &request.integration_id, ctx.now));
            // A legacy grant past what the integration offers is held down
            // to it first, so this grant never keeps one higher.
            for grant in &mut policy.profiles {
                if let Some(within) = clamp_to_offered(&offered, grant.max_capability_tier) {
                    grant.max_capability_tier = within;
                }
            }
            match &request.profile {
                Some(profile) => {
                    grant_named(&mut policy, profile, tier, None);
                    decline(ctx, profile, &request.place, false)?;
                }
                None => {
                    // A grant never lowers what the place had.
                    let had = policy.all_profiles.then_some(policy.max_capability_tier).and_then(|had| clamp_to_offered(&offered, had));
                    policy.all_profiles = true;
                    policy.max_capability_tier = had.map_or(tier, |had| had.max(tier));
                }
            }
            put_policy(ctx, policy)?;
        }
        IntegrationAccessDecision::AllowOnce => {
            if !thread_live(ctx, &request.thread)? {
                return conflict("the thread that asked has ended");
            }
            let mut grant = IntegrationThreadGrant {
                id: ctx.id(),
                thread: request.thread.clone(),
                place: request.place.clone(),
                integration_id: request.integration_id.clone(),
                profile: request.profile.clone(),
                max_capability_tier: tier,
                expires_at: ctx.now + ALLOW_ONCE_FOR_MS,
                request: Some(request.id.clone()),
                created_at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut grant)?;
            ctx.emit(
                EventKind::IntegrationAllowedOnce,
                ctx::row_ref(&grant),
                json!({
                    "grant": grant.id,
                    "thread": grant.thread,
                    "place": grant.place,
                    "integration_id": grant.integration_id,
                    "profile": grant.profile,
                    "tier": grant.max_capability_tier,
                    "expires_at": grant.expires_at,
                    "request": request.id,
                }),
            );
            request.grant = Some(grant.id);
        }
        IntegrationAccessDecision::Deny => {}
    }
    request.requested_tier = tier;
    request.state = IntegrationRequestState::Answered;
    request.decision = Some(a.decision);
    request.answered_by = by;
    request.answered_at = Some(ctx.now);
    ctx.put(&mut request)?;
    ctx.emit(
        EventKind::IntegrationAccessResolved,
        ctx::row_ref(&request),
        json!({ "request": request.id, "decision": a.decision, "grant": request.grant, "by": ctx.actor }),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------------ Git accounts

/// An id of `T`'s kind made from a Git account's: the same account always
/// moves to the same id.
fn made_from<T: std::str::FromStr>(prefix: &str, account: &GitAccountId) -> Option<T> {
    let (_, ulid) = account.as_str().split_once('_')?;
    format!("{prefix}{ulid}").parse().ok()
}

/// The live profile a Git account moved to, where there is one.
fn moved_profile(ctx: &Ctx, account: &GitAccount) -> R<Option<IntegrationProfileRow>> {
    Ok(profiles_of(ctx, git_integration_id(account.forge))?
        .into_iter()
        .find(|p| p.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()) == Some(&account.id)))
}

fn auth_of(account: &GitAccount) -> ProfileAuthState {
    match account.state {
        GitAccountState::Failing => ProfileAuthState::Expired,
        GitAccountState::Ok => ProfileAuthState::Ok,
        // Changed and not checked since: used by nobody until it is.
        GitAccountState::Unchecked => ProfileAuthState::Unchecked,
    }
}

fn node_of(sign_in: &GitSignIn) -> Option<NodeId> {
    match sign_in {
        GitSignIn::Cli { node, .. } => Some(node.clone()),
        GitSignIn::App { .. } => None,
    }
}

/// The places a Git account reaches now, and which of them it names
/// outright. Reached: each project, not archived, that binds a repository
/// to it or that its reach covers, and Personal & Home where its reach
/// covers work outside projects. Named: a project that binds a repository
/// to it or that its reach lists (`ProjectReach::Only`), and Personal &
/// Home. A project reached only broadly (`All`, a compartment) is not
/// named: a project made after the move is never given a moved account by
/// the Git screen (default deny; the member or an access request gives it).
fn places_of(ctx: &Ctx, account: &GitAccount, projects: &[Project]) -> R<(BTreeSet<IntegrationPlace>, BTreeSet<IntegrationPlace>)> {
    let (mut reached, mut named) = (BTreeSet::new(), BTreeSet::new());
    // A repository relinked from the account to the profile it moved to is
    // still bound to the account.
    let moved = moved_profile(ctx, account)?.map(|p| p.id);
    for project in projects.iter().filter(|p| p.state != ProjectState::Archived) {
        let binds = project
            .settings
            .repos
            .iter()
            .any(|r| r.git_account.as_ref() == Some(&account.id) || (moved.is_some() && r.profile == moved));
        let at = reach_ctx_of(Some(&project.id), ctx)?;
        let covers = account.reach.covers(&at);
        let listed = covers && matches!(&account.reach.projects, ProjectReach::Only { projects } if projects.contains(&project.id));
        let place = IntegrationPlace::Project { project: project.id.clone() };
        if binds || covers {
            reached.insert(place.clone());
        }
        if binds || listed {
            named.insert(place);
        }
    }
    if account.reach.covers(&ReachCtx::default()) {
        reached.insert(IntegrationPlace::Home);
        named.insert(IntegrationPlace::Home);
    }
    Ok((reached, named))
}

/// A slug for a moved account, free in its integration: its login's, then
/// with `-2`, `-3`… after it.
fn moved_slug(ctx: &Ctx, integration_id: &str, account: &GitAccount) -> R<String> {
    let mut base = profile_slug_of(&account.login);
    if base.is_empty() {
        base = "account".into();
    }
    let base: String = base.chars().take(PROFILE_SLUG_MOST - 4).collect::<String>().trim_end_matches('-').to_owned();
    let mut slug = base.clone();
    let mut n = 1;
    while free_slug(ctx, integration_id, &slug, None).is_err() {
        n += 1;
        slug = format!("{base}-{n}");
    }
    Ok(slug)
}

/// Moves one Git account, unless it moved already (its profile live, or
/// removed since). Its profile is a Standard one, as the account opened
/// pull requests; every place it reached is given it by name.
fn migrate_one(ctx: &mut Ctx, account: &GitAccount, projects: &[Project]) -> R<bool> {
    // Moved onto a profile the member had: once, even once it is removed.
    if account.moved_onto.is_some() {
        return Ok(false);
    }
    let profile_id: Option<IntegrationProfileId> = made_from("ipf_", &account.id);
    if let Some(id) = &profile_id {
        if ever_kept(ctx, RowKind::IntegrationProfile, id.as_str())? {
            return Ok(false);
        }
    }
    if moved_profile(ctx, account)?.is_some() {
        return Ok(false);
    }
    let integration_id = git_integration_id(account.forge);
    // The member's own profile of the same account, where there is one:
    // the account moves onto it, never beside it as a second.
    if let Some(profile) = same_account_profile(ctx, integration_id, account)? {
        attach_one(ctx, account, profile, projects)?;
        return Ok(true);
    }
    let connection = match connection_of(ctx, integration_id)? {
        Some(row) => row,
        None => {
            let id = match made_from::<IntegrationConnectionId>("icn_", &account.id) {
                Some(id) if !ever_kept(ctx, RowKind::IntegrationConnection, id.as_str())? => id,
                _ => ctx.id(),
            };
            let mut row = IntegrationConnectionRow {
                id,
                integration_id: integration_id.to_owned(),
                tier: git_integration_tier(account.forge),
                default_node_id: node_of(&account.sign_in),
                way: None,
                vault_state: None,
                enabled: true,
                proxy_allowed: None,
                // The forge's manifest is the hub's to hold it to.
                capability_tiers: Vec::new(),
                created_at: ctx.now,
                updated_at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::IntegrationConnected,
                ctx::row_ref(&row),
                json!({ "connection": row.id, "integration_id": row.integration_id, "tier": row.tier, "default_node": row.default_node_id, "git_account": account.id, "by": ctx.actor }),
            );
            row
        }
    };
    let slug = moved_slug(ctx, integration_id, account)?;
    let name = profile_name_check(&account.login).unwrap_or_else(|_| slug.clone());
    let mut git = GitProfileConfig::new(account.forge);
    git.base_url = account.base_url.clone();
    git.sign_in = Some(account.sign_in.clone());
    git.legacy_git_account = Some(account.id.clone());
    git.legacy_reach = Some(account.reach.clone());
    let mut profile = IntegrationProfileRow {
        allow_agent_managed_nodes: false,
        id: match profile_id {
            Some(id) => id,
            None => ctx.id(),
        },
        integration_id: integration_id.to_owned(),
        name,
        slug,
        account_label: account.login.clone(),
        host: Some(account.host.clone()),
        node_id: node_of(&account.sign_in),
        capability_tier: CapabilityTier::Standard,
        auth_state: auth_of(account),
        auth_reason: account.reason.clone(),
        git_config: Some(git),
        kept_by_member: Vec::new(),
        provider: None,
        fields: BTreeMap::new(),
        last_tested_at: None,
        health_consecutive_failures: 0,
        health_incident_epoch: 0,
        health_notified_epoch: 0,
        health_incident_at: None,
        health_last_ok_at: None,
        last_health_error: None,
        created_at: ctx.now,
        updated_at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut profile)?;
    // At the move, every place it reaches now: the access it has today.
    let (places, _) = places_of(ctx, account, projects)?;
    for place in &places {
        let key = integration_access_key(place, integration_id);
        let mut policy = ctx.get::<IntegrationAccessPolicy>(&key)?.unwrap_or_else(|| new_policy(place, integration_id, ctx.now));
        if grant_named(&mut policy, &profile.id, CapabilityTier::Standard, Some(&account.id)) {
            put_policy(ctx, policy)?;
        }
    }
    ctx.emit(
        EventKind::IntegrationGitMigrated,
        ctx::row_ref(&profile),
        json!({
            "git_account": account.id,
            "profile": profile.id,
            "connection": connection.id,
            "integration_id": integration_id,
            "places": places.iter().map(IntegrationPlace::key).collect::<Vec<_>>(),
        }),
    );
    Ok(true)
}

/// The forge profile the member made already for the account a Git
/// account signs in as, not moved from another: on its host (its server,
/// else its forge's usual one), and its account label the account's login
/// (in any case). One with no label is taken only where it is the one
/// profile of the integration on that host not moved from an account
/// (a single `Personal`).
fn same_account_profile(ctx: &Ctx, integration_id: &str, account: &GitAccount) -> R<Option<IntegrationProfileRow>> {
    let host = forge_host_of(&account.host);
    if host.is_empty() {
        return Ok(None);
    }
    let login = account.login.trim();
    let on_host: Vec<IntegrationProfileRow> = profiles_of(ctx, integration_id)?
        .into_iter()
        .filter(|p| p.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()).is_none())
        .filter(|p| p.forge_site().is_some_and(|site| site.host == host))
        .collect();
    if let Some(named) = on_host.iter().find(|p| !p.account_label.trim().is_empty() && p.account_label.trim().eq_ignore_ascii_case(login)) {
        return Ok(Some(named.clone()));
    }
    match on_host.as_slice() {
        [only] if only.account_label.trim().is_empty() => Ok(Some(only.clone())),
        _ => Ok(None),
    }
}

/// Whether a moved account's profile is one the member had already
/// (made by them for the same account), not one made for it at its move.
pub fn moved_onto_own(profile: &IntegrationProfileRow, account: &GitAccountId) -> bool {
    made_from::<IntegrationProfileId>("ipf_", account).as_ref() != Some(&profile.id)
}

/// The machine of its own `profile` has once the Git `account` it is on signs
/// in by `sign_in`: that one's, but where the member named it one, or it is
/// their own and its `connection` names one, which it stays on.
pub fn git_account_node(profile: &IntegrationProfileRow, account: &GitAccountId, sign_in: &GitSignIn, connection: Option<&IntegrationConnectionRow>) -> Option<NodeId> {
    let on_connection = moved_onto_own(profile, account) && connection.is_some_and(|c| c.default_node_id.is_some());
    if on_connection || profile.kept_by_member.contains(&IntegrationProfileField::Node) { profile.node_id.clone() } else { node_of(sign_in) }
}

/// Moves a Git account onto the member's own profile: its Git settings
/// name the account (the profile's own clone mode, pull requests, key and
/// server kept), its empty label, server and machine filled from it, and
/// what it had already kept as the member's (`kept_by_member`), so the Git
/// screen never writes over it. Every place the account reached is given
/// it by name, never lowering a grant there already. Where that moves it to
/// another machine or server, it is not checked yet ([`unchecked_if_moved`]),
/// and the event says so (`changed`).
fn attach_one(ctx: &mut Ctx, account: &GitAccount, mut profile: IntegrationProfileRow, projects: &[Project]) -> R<()> {
    let integration_id = profile.integration_id.clone();
    let connection_node = connection_of(ctx, &integration_id)?.and_then(|c| c.default_node_id);
    let was = forge_place(&profile, connection_node.as_ref());
    let mut kept = Vec::new();
    if !profile.account_label.trim().is_empty() {
        kept.push(IntegrationProfileField::AccountLabel);
    } else {
        profile.account_label = account.login.clone();
    }
    if profile.host.as_deref().is_some_and(|h| !h.trim().is_empty()) {
        kept.push(IntegrationProfileField::Host);
    } else {
        profile.host = Some(account.host.clone());
    }
    // A profile with no machine of its own runs on its connection's: it is
    // given the account's CLI machine only where the connection names none
    // (the CLI's machine is in its Git sign-in either way).
    if profile.node_id.is_some() {
        kept.push(IntegrationProfileField::Node);
    } else if connection_node.is_none() {
        profile.node_id = node_of(&account.sign_in);
    }
    let mut git = match profile.git_config.take() {
        Some(git) => {
            kept.push(IntegrationProfileField::Git);
            git
        }
        None => GitProfileConfig::new(account.forge),
    };
    git.forge = account.forge;
    if git.base_url.is_none() {
        git.base_url = account.base_url.clone();
    }
    if git.sign_in.is_none() {
        git.sign_in = Some(account.sign_in.clone());
    }
    git.legacy_git_account = Some(account.id.clone());
    git.legacy_reach = Some(account.reach.clone());
    profile.git_config = Some(git);
    for field in kept {
        if !profile.kept_by_member.contains(&field) {
            profile.kept_by_member.push(field);
        }
    }
    profile.kept_by_member.sort();
    let mut changed = vec!["git"];
    if unchecked_if_moved(&mut profile, &was, connection_node.as_ref()) {
        changed.push("auth_state");
    }
    profile.updated_at = ctx.now;
    ctx.put(&mut profile)?;
    let mut moved = account.clone();
    moved.moved_onto = Some(profile.id.clone());
    ctx.put(&mut moved)?;
    // Only the places the account names outright: the member's own
    // profile is never widened to every place a broad reach covers (those
    // keep the account's own Git sign-in, in seeding and pushes).
    let (_, places) = places_of(ctx, account, projects)?;
    for place in &places {
        let key = integration_access_key(place, &integration_id);
        let mut policy = ctx.get::<IntegrationAccessPolicy>(&key)?.unwrap_or_else(|| new_policy(place, &integration_id, ctx.now));
        if grant_named(&mut policy, &profile.id, CapabilityTier::Standard, Some(&account.id)) {
            put_policy(ctx, policy)?;
        }
    }
    let connection = connection_of(ctx, &integration_id)?.map(|c| c.id);
    ctx.emit(
        EventKind::IntegrationGitMigrated,
        ctx::row_ref(&profile),
        json!({
            "git_account": account.id,
            "profile": profile.id,
            "connection": connection,
            "integration_id": integration_id,
            "onto_existing": true,
            "changed": changed,
            "places": places.iter().map(IntegrationPlace::key).collect::<Vec<_>>(),
        }),
    );
    Ok(())
}

/// A repository's forge profile, as a project may bind it
/// (`project.set_repos`): there, of a forge's integration (`github`,
/// `gitlab`, `forgejo`, `git`), and given to the project by its policy (by
/// name, or every profile), whatever its sign-in is this moment.
pub(crate) fn repo_profile_ok(ctx: &Ctx, profile: &IntegrationProfileId, project: &ProjectId) -> R<()> {
    let Some(row) = ctx.get::<IntegrationProfileRow>(profile.as_str())? else {
        return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::IntegrationProfile, profile.as_str()) });
    };
    if git_forge_of(&row.integration_id).is_none() {
        return invalid(format!("{} is not a forge: a repository is reached through GitHub, GitLab or Forgejo", row.integration_id));
    }
    if connection_of(ctx, &row.integration_id)?.is_none() {
        return invalid(format!("{} is not connected", row.integration_id));
    }
    let place = IntegrationPlace::Project { project: project.clone() };
    let granted = ctx
        .get::<IntegrationAccessPolicy>(&integration_access_key(&place, &row.integration_id))?
        .is_some_and(|policy| policy.all_profiles || policy.named(&row.id).is_some());
    if !granted {
        return not_allowed(format!("the project may not use {}'s profile {}: give it the profile first", row.integration_id, row.name));
    }
    Ok(())
}

fn accounts_and_projects(ctx: &Ctx) -> R<(Vec<GitAccount>, Vec<Project>)> {
    let mut accounts = ctx.list::<GitAccount>("1", &[])?;
    accounts.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    let mut projects = ctx.list::<Project>("1", &[])?;
    projects.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    Ok((accounts, projects))
}

/// The move to on-by-default for other machines and sandboxes (`#26009`):
/// no connection is written. One its owner said nothing of now reads as on;
/// one its owner turned off (`proxy_allowed: false`) stays off, an explicit
/// choice kept. The connections the hub names (`turned_on`: each enabled,
/// nothing said, and unreachable from elsewhere before, as only the
/// catalog tells) and those kept off go in one `SettingChanged` entry, only
/// when it names any. Once per record
/// (`Workspace::integrations_proxy_default_migrated`, true on a new
/// workspace): run again, it is skipped and changes nothing.
pub(crate) fn migrate_proxy_default(ctx: &mut Ctx, a: &IntegrationMigrateProxyDefault) -> R<Output> {
    const COMMAND: &str = "hub.integration_migrate_proxy_default";
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return skipped("there is no workspace yet");
    };
    if workspace.integrations_proxy_default_migrated {
        return skipped("integrations are already on for other machines by default");
    }
    let rows = ctx.list::<IntegrationConnectionRow>("1", &[])?;
    let mut turned_on = Vec::new();
    for id in &a.turned_on {
        match rows.iter().find(|row| &row.id == id) {
            Some(row) if row.enabled && row.proxy_allowed.is_none() => {
                if !turned_on.iter().any(|t: &serde_json::Value| t["connection"] == json!(row.id)) {
                    turned_on.push(json!({ "connection": row.id, "integration_id": row.integration_id }));
                }
            }
            Some(_) => return invalid(format!("{id} is not an enabled connection its owner said nothing of")),
            None => return invalid(format!("there is no connection {id}")),
        }
    }
    let kept_off: Vec<serde_json::Value> = rows.iter().filter(|row| row.proxy_allowed == Some(false)).map(|row| json!({ "connection": row.id, "integration_id": row.integration_id })).collect();
    workspace.integrations_proxy_default_migrated = true;
    ctx.put(&mut workspace)?;
    if !turned_on.is_empty() {
        ctx.emit(
            EventKind::SettingChanged,
            ctx::row_ref(&workspace),
            json!({ "command": COMMAND, "by": ctx.actor, "turned_on": turned_on, "kept_off": kept_off, "ask": null }),
        );
    }
    Ok(Output::Done)
}

/// Moves every Git account not moved yet, and brings every moved one's
/// grants in step with the Git screen (`reconcile`): what the hub runs as
/// it starts. Run again with nothing changed, it changes nothing.
pub(crate) fn migrate_git(ctx: &mut Ctx, _a: &IntegrationMigrateGit) -> R<Output> {
    let (accounts, projects) = accounts_and_projects(ctx)?;
    let mut changed = 0;
    for account in &accounts {
        if migrate_one(ctx, account, &projects)? || reconcile_one(ctx, account, &projects)? {
            changed += 1;
        }
    }
    if changed == 0 {
        return skipped("every Git account is moved already");
    }
    Ok(Output::Done)
}

/// Brings connected built-ins to what their manifests say now
/// (`hub.integration_sync_catalog`), as the hub names them: a connection's
/// tier, its levels and its machine; each of its profiles' machine and way
/// in; and every level given past those offered now ([`hold_to_offered`]).
/// A plugin of the member's own is touched only where he updated it
/// (`plugin_sha256`), and then in its levels alone; a connection gone since
/// never is. Run again with nothing changed, it changes nothing, but an
/// update is said each time.
pub(crate) fn sync_catalog(ctx: &mut Ctx, a: &IntegrationSyncCatalog) -> R<Output> {
    let mut any = false;
    for entry in &a.entries {
        let Some(mut row) = ctx.get::<IntegrationConnectionRow>(entry.connection.as_str())? else { continue };
        let own = row.tier == IntegrationTier::Custom && entry.tier == IntegrationTier::Custom && entry.plugin_sha256.is_some();
        if !own && (row.tier == IntegrationTier::Custom || entry.tier == IntegrationTier::Custom) {
            continue;
        }
        let offered = offered_tiers_normalize(&entry.capability_tiers);
        let mut changed = Vec::new();
        if row.tier != entry.tier {
            row.tier = entry.tier;
            changed.push("tier");
        }
        if row.capability_tiers != offered {
            row.capability_tiers = offered.clone();
            changed.push("capability_tiers");
        }
        if own {
            changed.push("plugin");
        }
        if !own && entry.clear_default_node && row.default_node_id.take().is_some() {
            changed.push("default_node");
        }
        if !changed.is_empty() {
            any = true;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::IntegrationUpdated,
                ctx::row_ref(&row),
                match entry.plugin_sha256.as_ref().filter(|_| own) {
                    Some(sha256) => json!({ "connection": row.id, "integration_id": row.integration_id, "changed": changed, "manifest_sha256": sha256, "by": ctx.actor }),
                    None => json!({ "connection": row.id, "integration_id": row.integration_id, "changed": changed, "by": ctx.actor }),
                },
            );
        }
        for mut profile in profiles_of(ctx, &row.integration_id)? {
            let mut changed = Vec::new();
            if !own && entry.clear_profile_nodes && profile.node_id.take().is_some() {
                changed.push("node");
            }
            if let (false, Some(valid), Some(provider)) = (own, &entry.valid_providers, &profile.provider) {
                if !valid.contains(provider) {
                    profile.provider = None;
                    changed.push("provider");
                }
            }
            let clamped = clamp_to_offered(&offered, profile.capability_tier).filter(|tier| *tier != profile.capability_tier);
            if let Some(tier) = clamped {
                profile.capability_tier = tier;
                changed.push("capability_tier");
            }
            if changed.is_empty() {
                continue;
            }
            any = true;
            ctx.put(&mut profile)?;
            ctx.emit(
                EventKind::IntegrationProfileUpdated,
                ctx::row_ref(&profile),
                json!({ "profile": profile.id, "integration_id": profile.integration_id, "changed": changed, "connection": row.id, "by": ctx.actor }),
            );
            if let Some(tier) = clamped {
                clamp_to(ctx, &profile, tier)?;
            }
        }
        any |= hold_to_offered(ctx, &row.integration_id, &offered)?;
    }
    if !any {
        return skipped("connected integrations match the catalog already");
    }
    Ok(Output::Done)
}

/// Every level given of an integration, held to those it offers now
/// ([`clamp_to_offered`]: never raised, and left as it is where every
/// offered level is above it): each place's limits, of the whole
/// integration and by name, each open request and each Allow once.
/// [`clamp_to`] holds those of one profile alone; these name none too.
/// Whether anything changed.
fn hold_to_offered(ctx: &mut Ctx, integration_id: &str, offered: &[CapabilityTier]) -> R<bool> {
    let hold = |tier: &mut CapabilityTier| match clamp_to_offered(offered, *tier) {
        Some(held) if held != *tier => {
            *tier = held;
            true
        }
        _ => false,
    };
    let mut any = false;
    for mut policy in policies_of(ctx, integration_id)? {
        let mut held = hold(&mut policy.max_capability_tier);
        for grant in &mut policy.profiles {
            held |= hold(&mut grant.max_capability_tier);
        }
        if held {
            any = true;
            put_policy(ctx, policy)?;
        }
    }
    for mut request in open_requests(ctx, integration_id)? {
        if hold(&mut request.requested_tier) {
            any = true;
            ctx.put(&mut request)?;
        }
    }
    for mut grant in grants_of(ctx, integration_id)? {
        if hold(&mut grant.max_capability_tier) {
            any = true;
            ctx.put(&mut grant)?;
        }
    }
    Ok(any)
}

/// A Git account added on the Git screen moves at once (as the hub's start
/// would move it).
pub(crate) fn git_account_added(ctx: &mut Ctx, account: &GitAccount) -> R<()> {
    let (_, projects) = accounts_and_projects(ctx)?;
    migrate_one(ctx, account, &projects)?;
    Ok(())
}

/// Who a Git account reaches changed: the Git screen changed its reach or
/// the repositories a project binds, or a project was moved between
/// compartments, sealed or unsealed with its compartment, or archived.
/// Every moved account's grants follow (`reconcile_one`).
pub(crate) fn git_reach_changed(ctx: &mut Ctx) -> R<()> {
    let (accounts, projects) = accounts_and_projects(ctx)?;
    for account in &accounts {
        reconcile_one(ctx, account, &projects)?;
    }
    Ok(())
}

/// [`git_reach_changed`] after a project move, seal or archive that
/// changed something; one that was skipped changed no one's reach.
pub(crate) fn reach_changed_by(ctx: &mut Ctx, out: Output) -> R<Output> {
    if !matches!(out, Output::Skipped { .. }) {
        git_reach_changed(ctx)?;
    }
    Ok(out)
}

/// A moved account's grants, in step with the Git screen while both
/// screens stand. Only the grants the move gave (`from_git_account`) are
/// the Git screen's to change; one the member set, or a place the member
/// took it from (`declined_places`), is left as it is.
/// - Taken away where the account no longer reaches.
/// - Given where the account now names a place outright (a repository
///   bound there, a project its reach lists, Personal & Home). A project
///   reached only broadly is not given it (default deny).
///
/// Its kept reach follows too. Whether anything changed.
fn reconcile_one(ctx: &mut Ctx, account: &GitAccount, projects: &[Project]) -> R<bool> {
    let Some(mut profile) = moved_profile(ctx, account)? else {
        return Ok(false);
    };
    let integration_id = profile.integration_id.clone();
    let (reached, named) = places_of(ctx, account, projects)?;
    let declined: Vec<IntegrationPlace> = profile.git_config.as_ref().map(|g| g.declined_places.clone()).unwrap_or_default();
    let mut changed = false;
    let mut given: BTreeSet<IntegrationPlace> = BTreeSet::new();
    for mut policy in policies_of(ctx, &integration_id)? {
        let Some(grant) = policy.named(&profile.id) else { continue };
        given.insert(policy.place.clone());
        if grant.from_git_account.as_ref() == Some(&account.id) && !reached.contains(&policy.place) {
            policy.profiles.retain(|g| g.profile != profile.id);
            put_policy(ctx, policy)?;
            changed = true;
        }
    }
    for place in named.iter().filter(|p| !given.contains(*p) && !declined.contains(*p)) {
        let key = integration_access_key(place, &integration_id);
        let mut policy = ctx.get::<IntegrationAccessPolicy>(&key)?.unwrap_or_else(|| new_policy(place, &integration_id, ctx.now));
        if grant_named(&mut policy, &profile.id, CapabilityTier::Standard, Some(&account.id)) {
            put_policy(ctx, policy)?;
            changed = true;
        }
    }
    if let Some(git) = profile.git_config.as_mut().filter(|g| g.legacy_reach.as_ref() != Some(&account.reach)) {
        git.legacy_reach = Some(account.reach.clone());
        ctx.put(&mut profile)?;
        changed = true;
    }
    Ok(changed)
}

/// A moved Git account changed or checked on the Git screen: its profile
/// follows (its login, server, machine, sign-in and state), save what the
/// member changed on the profile itself (`kept_by_member`).
pub(crate) fn git_account_changed(ctx: &mut Ctx, account: &GitAccount) -> R<()> {
    let Some(mut profile) = moved_profile(ctx, account)? else {
        return Ok(());
    };
    let mine = |field| profile.kept_by_member.contains(&field);
    let (keep_label, keep_host, keep_git) = (mine(IntegrationProfileField::AccountLabel), mine(IntegrationProfileField::Host), mine(IntegrationProfileField::Git));
    let mut changed = Vec::new();
    if !keep_label && profile.account_label != account.login {
        profile.account_label = account.login.clone();
        changed.push("account_label");
    }
    if !keep_host && profile.host.as_deref() != Some(account.host.as_str()) {
        profile.host = Some(account.host.clone());
        changed.push("host");
    }
    // The member's own profile follows the account's machine only where it
    // was given it (its connection names none).
    let connection = if moved_onto_own(&profile, &account.id) { connection_of(ctx, &profile.integration_id)? } else { None };
    let node = git_account_node(&profile, &account.id, &account.sign_in, connection.as_ref());
    let moved = profile.node_id != node;
    if moved {
        profile.node_id = node;
        changed.push("node");
    }
    if let Some(git) = profile.git_config.as_mut().filter(|_| !keep_git) {
        if git.sign_in.as_ref() != Some(&account.sign_in) {
            git.sign_in = Some(account.sign_in.clone());
            changed.push("git");
        }
    }
    // A profile the member had already is checked on its own (its
    // integration's health): the Git screen's check never says for it.
    let own = moved_onto_own(&profile, &account.id);
    let auth = auth_of(account);
    let good_again = !own && auth == ProfileAuthState::Ok && profile.auth_state != ProfileAuthState::Ok;
    if !own && (profile.auth_state != auth || profile.auth_reason != account.reason) {
        profile.auth_state = auth;
        profile.auth_reason = account.reason.clone();
        changed.push("auth_state");
    }
    // Moved with it, what its last check found is of the machine it left, as
    // for a move of its own ([`profile_update`]). Not another forge's
    // (`git`), which no check of its own would find good again.
    if own && moved && !profile.forge_servers().is_empty() && unchecked_again(&mut profile) {
        changed.push("auth_state");
    }
    // Signed in again on the Git screen: its health starts over, as a check
    // that passed would leave it (no failures in a row, no error kept).
    if good_again {
        profile.health_consecutive_failures = 0;
        profile.last_health_error = None;
        profile.health_last_ok_at = Some(ctx.now);
    }
    if changed.is_empty() {
        return Ok(());
    }
    ctx.put(&mut profile)?;
    ctx.emit(
        EventKind::IntegrationProfileUpdated,
        ctx::row_ref(&profile),
        json!({ "profile": profile.id, "integration_id": profile.integration_id, "changed": changed, "git_account": account.id, "by": ctx.actor }),
    );
    // And its open sign-in asks are answered by themselves.
    if good_again {
        super::ask::integration_profile_healthy(ctx, &profile)?;
    }
    Ok(())
}

/// A moved Git account removed on the Git screen takes the profile made
/// for it. A profile the member had already ([`attach_one`]) stays: it
/// lets go of the account (its Git settings no longer name it, a sign-in
/// that was the account's goes, and the grants the move gave are taken
/// back), and is the member's own as before: not checked yet where that moves
/// it to another machine or server ([`unchecked_if_moved`]).
pub(crate) fn git_account_gone(ctx: &mut Ctx, account: &GitAccount) -> R<()> {
    let Some(mut profile) = moved_profile(ctx, account)? else {
        return Ok(());
    };
    if !moved_onto_own(&profile, &account.id) {
        return remove_profile(ctx, &profile, "git_account_removed");
    }
    let connection_node = connection_of(ctx, &profile.integration_id)?.and_then(|c| c.default_node_id);
    let was = forge_place(&profile, connection_node.as_ref());
    // What the move filled in goes with it; what the member had or has
    // set since (`kept_by_member`) stays.
    let mine = |field| profile.kept_by_member.contains(&field);
    let (keep_label, keep_host, keep_node, keep_git) = (
        mine(IntegrationProfileField::AccountLabel),
        mine(IntegrationProfileField::Host),
        mine(IntegrationProfileField::Node),
        mine(IntegrationProfileField::Git),
    );
    if !keep_label {
        profile.account_label = String::new();
    }
    if !keep_host {
        profile.host = None;
    }
    if !keep_node {
        profile.node_id = None;
    }
    if keep_git {
        if let Some(git) = profile.git_config.as_mut() {
            git.legacy_git_account = None;
            git.legacy_reach = None;
            git.declined_places.clear();
            if git.sign_in.as_ref() == Some(&account.sign_in) {
                git.sign_in = None;
            }
        }
    } else {
        profile.git_config = None;
    }
    profile.kept_by_member.clear();
    let mut changed = vec!["git"];
    if unchecked_if_moved(&mut profile, &was, connection_node.as_ref()) {
        changed.push("auth_state");
    }
    profile.updated_at = ctx.now;
    ctx.put(&mut profile)?;
    for mut policy in policies_of(ctx, &profile.integration_id)? {
        let before = policy.profiles.len();
        policy.profiles.retain(|g| !(g.profile == profile.id && g.from_git_account.as_ref() == Some(&account.id)));
        if policy.profiles.len() != before {
            put_policy(ctx, policy)?;
        }
    }
    ctx.emit(
        EventKind::IntegrationProfileUpdated,
        ctx::row_ref(&profile),
        json!({ "profile": profile.id, "integration_id": profile.integration_id, "changed": changed, "git_account": account.id, "by": ctx.actor }),
    );
    Ok(())
}

// ------------------------------------------------------------- reading

/// Reads what `reaching_of` needs from a store.
struct StoreLook<'a>(&'a SqliteStore);

impl ReachLookup for StoreLook<'_> {
    type Error = StoreError;
    /// Removed or not: a removed parent's wall still holds its helpers.
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, StoreError> {
        self.0.find_any_thread(id.as_str())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        self.0.find(id.as_str())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, StoreError> {
        self.0.find(id.as_str())
    }
}

/// What a store holds of an integration: its connection, its profiles, what
/// each place may use of it and the Allow once grants of it to `thread`, read
/// alone, so another integration's that does not read, or another thread's
/// grant, is no error here. For a place alone, no grant is read: one is a
/// thread's, and gives a place nothing (`resolve_integration_access`).
fn held_in(store: &SqliteStore, thread: Option<&ThreadId>, integration_id: &str) -> Result<Held, StoreError> {
    let grants = match thread {
        Some(thread) => store.integration_grants_of_in(thread, integration_id)?,
        None => Vec::new(),
    };
    Ok(Held {
        connections: store.integration_connection_of(integration_id)?.into_iter().collect(),
        profiles: store.integration_profiles_of(integration_id)?,
        policies: store.integration_policies_of(integration_id)?,
        grants,
    })
}

/// What a thread may do with an integration's profile at `now`, where it
/// would run, read from a store: its work is every side of its line
/// (`reaching_of`). Pass the hub's `access_policy::runtime_of` answer as
/// it is: none means unknown, and only a place scoped everywhere
/// (`RuntimeScope::All`) then gives anything. A thread that is not there,
/// or is a contact's conversation, gets none.
pub fn resolve_access_for_thread(
    store: &SqliteStore,
    thread: &ThreadId,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    runtime: Option<&EffectiveRuntime>,
    now: Millis,
) -> Result<Option<EffectiveIntegrationAccess>, StoreError> {
    let held = held_in(store, Some(thread), integration_id)?;
    thread_access(store, thread, &held, integration_id, profile, runtime, now)
}

/// The level a thread was given of an integration's profile, as
/// [`resolve_access_for_thread`] reads it but for the levels the
/// integration offers: a grant below every one of them gives nothing there,
/// and is told apart here from no grant at all. For the words of a refusal
/// alone, so a level and never an access: nothing runs by it.
pub fn given_level_for_thread(
    store: &SqliteStore,
    thread: &ThreadId,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    runtime: Option<&EffectiveRuntime>,
    now: Millis,
) -> Result<Option<CapabilityTier>, StoreError> {
    let mut held = held_in(store, Some(thread), integration_id)?;
    for connection in &mut held.connections {
        connection.capability_tiers.clear();
    }
    Ok(thread_access(store, thread, &held, integration_id, profile, runtime, now)?.map(|access| access.capability_tier))
}

fn thread_access(
    store: &SqliteStore,
    thread: &ThreadId,
    held: &Held,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    runtime: Option<&EffectiveRuntime>,
    now: Millis,
) -> Result<Option<EffectiveIntegrationAccess>, StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else {
        return Ok(None);
    };
    if row.contact_conversation() {
        return Ok(None);
    }
    let reaching = reaching_of(&row, &StoreLook(store))?;
    Ok(resolve_integration_access(&held.view(), &IntegrationWork::thread(&reaching, &row, runtime), integration_id, profile, now))
}

/// The places a thread's work holds an integration in: each project any
/// side of it is in, else Personal & Home.
pub fn places_of_thread(store: &SqliteStore, thread: &ThreadId) -> Result<Vec<IntegrationPlace>, StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else {
        return Ok(Vec::new());
    };
    let reaching = reaching_of(&row, &StoreLook(store))?;
    Ok(IntegrationPlace::of_work(&reaching))
}

/// What a place alone may do with an integration's profile at `now`, read
/// from a store: what Settings shows, no thread and no runtime asked.
pub fn resolve_access_for_place(
    store: &SqliteStore,
    place: &IntegrationPlace,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    now: Millis,
) -> Result<Option<EffectiveIntegrationAccess>, StoreError> {
    let reaching = Reaching::work(reach_ctx_of(place.project(), &StoreLook(store))?);
    let held = held_in(store, None, integration_id)?;
    Ok(resolve_integration_access(&held.view(), &IntegrationWork::place(&reaching), integration_id, profile, now))
}

/// What a place's own work, run at `runtime`, may do with an integration's
/// profile at `now`, read from a store: as [`resolve_access_for_place`],
/// held to the place's runtime scope as a thread there would be
/// (`IntegrationWork::place_at`): a project's repositories cloned into a
/// cloud sandbox of a provider, before any thread runs there.
pub fn resolve_access_for_place_at(
    store: &SqliteStore,
    place: &IntegrationPlace,
    integration_id: &str,
    profile: Option<&IntegrationProfileId>,
    runtime: &EffectiveRuntime,
    now: Millis,
) -> Result<Option<EffectiveIntegrationAccess>, StoreError> {
    let reaching = Reaching::work(reach_ctx_of(place.project(), &StoreLook(store))?);
    let held = held_in(store, None, integration_id)?;
    Ok(resolve_integration_access(&held.view(), &IntegrationWork::place_at(&reaching, runtime), integration_id, profile, now))
}
