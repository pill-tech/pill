//! A member's tier choices: the levels a command leaves out filled in
//! ([`fill_default_tiers`]), those it names held to what the integration
//! offers ([`tier_ok_in`], [`grant_ok`]), and a member's integration commands
//! checked before the record takes them ([`check_member_command`]).

use super::*;

/// Whether a JSON field is left out or `null`.
fn unsaid(map: &serde_json::Map<String, Value>, key: &str) -> bool {
    map.get(key).is_none_or(Value::is_null)
}

/// A member's `integration.profile_add` or `integration.set_access` with
/// its level left out, filled in from `catalog` before the command is
/// read: the most level the manifest offers (`admin` of three, `standard`
/// of `read_only` and `standard`, `read_only` of `read_only` alone). A
/// level said outright is kept, and one not offered is still refused
/// ([`check_member_command`]); an integration that offers no levels is
/// left to the command's own default (`standard`). A place's grant of a
/// named profile is held to that profile's own level as `profile_tier`
/// reads it (by id or slug), since a place is never given a profile past
/// its own: a profile it does not know is given the most offered, for the
/// record to refuse as it refuses any unknown profile.
pub fn fill_default_tiers_in(catalog: &Catalog, name: &str, args: &mut Value, profile_tier: &dyn Fn(&str) -> Option<CapabilityTier>) {
    if !matches!(name, "integration.profile_add" | "integration.set_access") {
        return;
    }
    let Some(map) = args.as_object_mut() else { return };
    let Some(entry) = map.get("integration_id").and_then(Value::as_str).and_then(|id| catalog.get(&id.to_lowercase())) else { return };
    let offered = entry.offered_tiers();
    if offered.is_empty() {
        return;
    }
    let top = highest_offered_tier(&offered);
    let most = json!(top.as_str());
    match name {
        "integration.profile_add" => {
            if unsaid(map, "capability_tier") {
                map.insert("capability_tier".into(), most);
            }
        }
        _ => {
            if map.get("all_profiles").and_then(Value::as_bool) == Some(true) && unsaid(map, "max_capability_tier") {
                map.insert("max_capability_tier".into(), most.clone());
            }
            if let Some(Value::Array(grants)) = map.get_mut("profiles") {
                for grant in grants.iter_mut().filter_map(Value::as_object_mut) {
                    if unsaid(grant, "max_capability_tier") {
                        let own = grant.get("profile").and_then(Value::as_str).and_then(profile_tier);
                        let tier = own.and_then(|own| clamp_to_offered(&offered, top.min(own))).unwrap_or(top);
                        grant.insert("max_capability_tier".into(), json!(tier.as_str()));
                    }
                }
            }
        }
    }
}

/// The profiles a place's `integration.set_access` names with no level:
/// the ones whose own level the record is read for.
pub(super) fn grants_to_fill(name: &str, args: &Value) -> Vec<String> {
    if name != "integration.set_access" {
        return Vec::new();
    }
    let Some(Value::Array(grants)) = args.get("profiles") else { return Vec::new() };
    grants.iter().filter_map(Value::as_object).filter(|g| unsaid(g, "max_capability_tier")).filter_map(|g| g.get("profile").and_then(Value::as_str)).map(str::to_owned).collect()
}

/// [`fill_default_tiers_in`] with the hub's catalog (the built-ins and the
/// owner's approved plugins) and, for a place's grants named with no
/// level, each profile's own level as the record keeps it.
pub async fn fill_default_tiers(way: &WayIn, name: &str, args: &mut Value) {
    let wanted = grants_to_fill(name, args);
    let mut own: BTreeMap<String, CapabilityTier> = BTreeMap::new();
    if let (false, Some(integration)) = (wanted.is_empty(), args.get("integration_id").and_then(Value::as_str).map(str::to_lowercase)) {
        let read = way
            .record
            .read(move |store| {
                let mut found = BTreeMap::new();
                for row in store.integration_profiles_of(&integration)? {
                    if let Some(key) = wanted.iter().find(|w| row.id.as_str() == w.as_str() || row.slug == **w) {
                        found.insert(key.clone(), row.capability_tier);
                    }
                }
                Ok(found)
            })
            .await;
        // Not read: each grant takes the most offered, and the record
        // holds it to the profile's own as it always does.
        own = read.unwrap_or_default();
    }
    fill_default_tiers_in(&way.custom_plugins.for_agents(), name, args, &|profile| own.get(profile).copied());
}

/// Refused unless `catalog`'s manifest for `integration` offers `tier` (one
/// not in the catalog: any).
pub fn tier_ok_in(catalog: &Catalog, integration: &str, tier: CapabilityTier) -> Result<(), Rejected> {
    let Some(entry) = catalog.get(&integration.to_lowercase()) else { return Ok(()) };
    let offered = entry.offered_tiers();
    if tier_offered(&offered, tier) {
        return Ok(());
    }
    Err(Rejected::invalid(format!("{} offers only {}: {} is not one of its levels", entry.name(), format_offered_tiers(&offered), tier.as_str())))
}

/// Whether a member may grant a request for `requested` on a connection the
/// record keeps with `kept` levels, when the live manifest offers `offered`:
/// a level it does not offer is granted only where the record holds it
/// down to one it does (the connection keeps a non-empty subset of them);
/// never one below them all, and never on a connection that keeps none.
pub fn grant_ok(offered: &[CapabilityTier], kept: &[CapabilityTier], requested: CapabilityTier) -> Result<(), Rejected> {
    if offered.is_empty() || tier_offered(offered, requested) {
        return Ok(());
    }
    let held = !kept.is_empty() && kept.iter().all(|t| offered.contains(t));
    if clamp_to_offered(offered, requested).is_none() || !held {
        return Err(Rejected::conflict(format!(
            "this request is for {}, and this integration offers only {}: deny it, and the thread asks again for one it offers",
            requested.as_str(),
            format_offered_tiers(offered)
        )));
    }
    Ok(())
}

/// The fields of the way in `provider` whose values say whose account a
/// profile's own files were written for: those a template seed file
/// (`profiles.seed_files`) is written with that are required, a `url` or an
/// `email`. None for a way the manifest does not name.
pub fn account_fields<'a>(manifest: &'a IntegrationManifest, provider: Option<&str>) -> Vec<&'a pill_plugin::integration::AuthField> {
    let Ok(way) = manifest.way(provider) else { return Vec::new() };
    let written = manifest.seed_template_fields(provider);
    way.fields.iter().filter(|field| written.contains(&field.name) && (field.required || matches!(field.field_type, FieldType::Url | FieldType::Email))).collect()
}

/// [`account_fields`] by name for every way in that has any, under its id
/// (`""` where the integration has one way): `profiles.account_fields` as
/// the setup sheet reads it.
pub fn account_fields_by_way(manifest: &IntegrationManifest) -> BTreeMap<String, Vec<String>> {
    let ways = manifest.auth.ways();
    let named = ways.iter().map(|way| (way.provider.unwrap_or_default().to_owned(), account_fields(manifest, way.provider).into_iter().map(|field| field.name.clone()).collect::<Vec<_>>()));
    named.filter(|(_, fields)| !fields.is_empty()).collect()
}

/// A connection's levels are the catalog's manifest's, never a client's:
/// none for an integration the catalog does not hold. Where it comes from
/// (`tier`) is the manifest's too where the client named none, as the app
/// never does: left at its default, a hosted server's would read as drifted
/// at the next start ([`sync_catalog`]).
pub fn connect_tiers_in(catalog: &Catalog, connect: &mut pill_proto::IntegrationConnect) {
    let entry = catalog.get(&connect.integration_id.to_lowercase());
    connect.capability_tiers = entry.map(Entry::offered_tiers).unwrap_or_default();
    if let Some(entry) = entry.filter(|_| connect.tier == pill_proto::IntegrationTier::default()) {
        connect.tier = record_tier(entry);
    }
}

/// A member's integration command held to the levels the catalog's
/// manifest offers, before the record reads it: a connection is kept with
/// the manifest's levels (never a client's), and a profile, a place's
/// access or a granted request at a level it does not offer is refused.
/// Called for a member's command, and for a thread's that the record asks
/// him about or applies on his word (`WayIn::thread_checks_integration`),
/// which is told nothing of a plugin agents do not see: one in test, or no
/// longer passing its checks, is refused it as an id nothing has is. Anyone
/// else's is the record's to refuse (`MembersOnly`), with nothing of the
/// catalog said.
pub async fn check_member_command(way: &WayIn, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
    // The built-ins and the owner's approved plugins.
    let known = way.custom_plugins.for_agents();
    let catalog = &*known;
    let failed = |err: crate::record::RecordError| Rejected::Failed { error: err.to_string() };
    match command {
        Command::IntegrationConnect(connect) => {
            // A built-in held back until its sign-in is ready.
            if is_withheld_built_in(&connect.integration_id, |feature| way.offers_feature(feature)) {
                return Err(Rejected::invalid(format!("{} is temporarily disabled while its sign-in flow is being upgraded", connect.integration_id.trim())));
            }
            // A thread connects only what agents see. Refused here, never
            // left to the member's yes: on his direct word the record
            // applies it at once, and nothing looks at it again.
            if matches!(actor, Actor::Thread { .. }) {
                let id = connect.integration_id.trim().to_lowercase();
                if catalog.get(&id).is_none() {
                    return Err(Rejected::invalid(format!("no integration `{id}` in the catalog")));
                }
            }
            // One of the owner's plugins is connected once it is approved
            // (`integration.plugin_approve`), never while it is in test, and
            // never once it no longer passes its checks. A thread that names
            // a built-in of the same id is told of that one only where it may
            // see its machine; elsewhere it connects the built-in, as where
            // no such plugin is kept, since any refusal would tell of it.
            match way.custom_plugins.kept_as(&connect.integration_id) {
                Some(Ok(plugin)) if plugin.state == crate::custom_plugins::CustomPluginState::Test => {
                    return Err(Rejected::invalid(format!("{} is in test: approve it first", plugin.id)));
                }
                Some(Err(why)) => {
                    let id = connect.integration_id.trim().to_lowercase();
                    let told = match actor.thread() {
                        Some(thread) => broken_seen(way, thread, &id).await?,
                        None => true,
                    };
                    if told {
                        return Err(Rejected::invalid(format!("{id} no longer passes its checks ({why}): remove it, then add it again")));
                    }
                }
                _ => {}
            }
            // A machine named as its default whose system the integration
            // does not run on (a Mac-only one on a Linux machine): refused
            // in words, never connected to fail at install. A machine of
            // unknown system is let through.
            if let (Some(node), Some(entry)) = (&connect.default_node, catalog.get(&connect.integration_id.trim().to_lowercase())) {
                if let Some(why) = node_os_refusal(way, entry, node).await? {
                    return Err(Rejected::invalid(why));
                }
            }
            connect_tiers_in(catalog, connect)
        }
        // A connection's default machine moved, or a profile kept on a
        // machine of its own: held to the systems the integration runs on,
        // as Connect is ([`node_os_refusal`]).
        Command::IntegrationUpdate(update) => {
            if let Some(node) = &update.default_node {
                let id = update.connection.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationConnectionRow>(id.as_str())).await.map_err(failed)?;
                if let Some(entry) = row.and_then(|row| catalog.get(&row.integration_id.to_lowercase())) {
                    if let Some(why) = node_os_refusal(way, entry, node).await? {
                        return Err(Rejected::invalid(why));
                    }
                }
            }
        }
        Command::IntegrationProfileAdd(add) => {
            tier_ok_in(catalog, &add.integration_id, add.capability_tier)?;
            if let (Some(node), Some(entry)) = (&add.node, catalog.get(&add.integration_id.trim().to_lowercase())) {
                if let Some(why) = node_os_refusal(way, entry, node).await? {
                    return Err(Rejected::invalid(why));
                }
            }
        }
        Command::IntegrationProfileUpdate(update) => {
            if let Some(node) = &update.node {
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some(entry) = row.and_then(|row| catalog.get(&row.integration_id.to_lowercase())) {
                    if let Some(why) = node_os_refusal(way, entry, node).await? {
                        return Err(Rejected::invalid(why));
                    }
                }
            }
            // A way named, or the way cleared (back to the legacy one): both
            // move the profile.
            let cleared = update.clear.contains(&pill_proto::IntegrationProfileField::Provider);
            if update.provider.is_some() || cleared {
                let provider = if cleared { None } else { update.provider.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned) };
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some((row, entry)) = row.as_ref().and_then(|row| catalog.get(&row.integration_id.to_lowercase()).map(|entry| (row, entry))) {
                    provider_switch_ok(entry, row, provider.as_deref()).map_err(Rejected::invalid)?;
                }
            }
            if let Some(tier) = update.capability_tier {
                let id = update.profile.clone();
                let row = way.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)?;
                if let Some(row) = row {
                    tier_ok_in(catalog, &row.integration_id, tier)?;
                }
            }
        }
        Command::IntegrationSetAccess(set) => {
            if set.all_profiles {
                tier_ok_in(catalog, &set.integration_id, set.max_capability_tier)?;
            }
            for grant in &set.profiles {
                tier_ok_in(catalog, &set.integration_id, grant.max_capability_tier).map_err(|refused| match refused {
                    Rejected::Invalid { reason } => Rejected::invalid(format!("profile {}: {reason}", grant.profile)),
                    other => other,
                })?;
            }
        }
        Command::IntegrationResolveAccessRequest(resolve) if resolve.decision != pill_proto::IntegrationAccessDecision::Deny => {
            let id = resolve.request.clone();
            let found = way
                .record
                .read(move |store| {
                    let Some(request) = store.find::<IntegrationAccessRequestRow>(id.as_str())?.filter(|r| r.state == IntegrationRequestState::Open) else { return Ok(None) };
                    let kept = store.integration_connection_of(&request.integration_id)?.map(|c| c.capability_tiers).unwrap_or_default();
                    Ok(Some((request.integration_id, request.requested_tier, kept)))
                })
                .await
                .map_err(failed)?;
            if let Some((integration, requested, kept)) = found {
                if let Some(entry) = catalog.get(&integration) {
                    grant_ok(&entry.offered_tiers(), &kept, requested)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}
