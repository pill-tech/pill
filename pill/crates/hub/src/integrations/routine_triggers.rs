//! Routines' triggers and polls: what a routine may use where its work is
//! ([`routine_use`]), its trigger or poll planned as a run
//! ([`plan_trigger`], [`plan_routine_poll`]), and one checked before it is
//! kept ([`check_routine_command`]).

use super::*;

/// What a routine is told when its place is not given the integration's
/// profile it names: the same words whether the profile is not there, is
/// another integration's, or is not given.
pub const ROUTINE_NOT_GIVEN: &str = "this routine's place is not given that integration's profile: the owner gives it in Settings, Integrations";

/// The place a routine's work is in, as an integration's access names it:
/// its project, or Personal & Home.
pub fn routine_place(scope: &pill_proto::Scope) -> pill_proto::IntegrationPlace {
    match scope {
        pill_proto::Scope::Project { project } => pill_proto::IntegrationPlace::Project { project: project.clone() },
        pill_proto::Scope::Workspace => pill_proto::IntegrationPlace::Home,
    }
}

/// A routine's use of one integration's profile, as the record gives it
/// to the routine's place now.
#[derive(Clone, Debug)]
pub struct RoutineUse {
    /// None for an integration with no profiles.
    pub profile: Option<IntegrationProfileRow>,
    pub access: EffectiveIntegrationAccess,
    /// Whether the owner opted the connection in for other machines.
    pub owner_proxy: Option<bool>,
}

/// What a routine's place (`scope`) may do with an integration's profile,
/// named by its id or slug (`default` for one with no profiles), read
/// from a store: none when it is not given, not there, or another
/// integration's. As a place's own question: no thread, no Allow once.
/// `at`: the runtime the use is made from (a gate's node), held to the
/// place's runtime scope as a thread there would be
/// (`IntegrationWork::place_at`); none for a trigger, which runs on its
/// host's own manifest words. Read from this integration's rows alone.
pub fn routine_use(store: &SqliteStore, scope: &pill_proto::Scope, integration: &str, profile_named: &str, at: Option<&EffectiveRuntime>, now: pill_proto::Millis) -> Result<Option<RoutineUse>, pill_record::StoreError> {
    let profiles = store.integration_profiles_of(integration)?;
    let profile = profiles.iter().find(|p| p.id.as_str() == profile_named || p.slug == profile_named).cloned();
    if profile.is_none() && !(profiles.is_empty() && profile_named == DEFAULT_PROFILE) {
        return Ok(None);
    }
    let place = routine_place(scope);
    let Some(access) = pill_record::resolve_integration_access_for_place(store, &place, integration, profile.as_ref().map(|p| &p.id), now)? else {
        return Ok(None);
    };
    // The place's policy is the only grant a routine has (no Allow once):
    // where its use is made from is held to that policy's runtime scope,
    // as `IntegrationWork::place_at` holds it.
    if let Some(at) = at {
        let scope = store.integration_policies_of(integration)?.into_iter().find(|p| p.place == place).map(|p| p.runtime);
        let holds = scope.is_none_or(|runtime| pill_proto::AccessPolicy { audience: pill_proto::AudienceScope::All, runtime }.runtime_allows(Some(at)));
        if !holds {
            return Ok(None);
        }
    }
    let owner_proxy = store.integration_connection_of(integration)?.and_then(|c| c.proxy_allowed);
    Ok(Some(RoutineUse { profile, access, owner_proxy }))
}

/// The run an integration's trigger makes for a routine, held to every
/// check an agent's call is (the manifest's blocked subcommands and flags,
/// the place's level, the profile's bound arguments), on the node that
/// keeps the profile: or why it may not run. Never on a remote MCP server,
/// never a webhook, never a filter script where the manifest says
/// `filter_script_supported: false` (`filtered`: the routine has a gate).
/// Held in the host's own sandbox, as a call from elsewhere is, unless its
/// manifest says it needs what is the host's own ([`trigger_confined`]:
/// iMessage's `~/Library/Messages`, Apple Calendar's access): such a
/// trigger runs on its host as a thread there would, its own manifest's
/// words alone, every other check (blocked subcommands and flags, the
/// cursor's, secrets in its environment alone, scrubbing) kept.
pub fn plan_trigger(entry: &Entry, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, filtered: bool, cursor_epoch: &str) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    if let Some(why) = trigger.lost_scope() {
        return Err(why);
    }
    let spec = entry.manifest.routine_trigger(&trigger.trigger_id, trigger.poll_interval_secs, filtered)?;
    // As the routine narrows it, its parameters filled: every check below
    // reads the words that run.
    let args = entry.manifest.trigger_args(spec, &trigger.params, trigger.match_filter.as_ref())?;
    plan_trigger_run(entry, spec, args, trigger, used, cursor_epoch)
}

/// The machine a hosted (`remote_mcp`) server's triggers run at: this hub,
/// which holds that sign-in and calls the server itself. An id no machine is
/// ever paired under, so nothing kept for one is ever read as a node's.
pub const HUB_TRIGGER_HOST: &str = "nod_00000000000000000000000HVB";

/// [`HUB_TRIGGER_HOST`], as a node's id.
pub fn hub_trigger_host() -> NodeId {
    NodeId::parse(HUB_TRIGGER_HOST).expect("26 Crockford characters, the first a zero, are a ULID")
}

/// Whether what runs at `host` runs in this hub ([`HUB_TRIGGER_HOST`]).
pub fn runs_in_hub(host: &NodeId) -> bool {
    host.as_str() == HUB_TRIGGER_HOST
}

/// Why a trigger that calls an MCP server's tool does not run on a hub that
/// does not offer them.
pub const MCP_TRIGGERS_NOT_OFFERED: &str = "`integration_mcp_triggers` is not enabled on this hub: it runs no trigger that polls an MCP server's tool";

/// Whether `trigger` is one of `entry`'s that polls an MCP server's tool.
pub fn polls_a_tool(entry: &Entry, trigger: &str) -> bool {
    entry.manifest.triggers.iter().any(|t| t.id == trigger && t.kind == pill_plugin::integration::TriggerKind::McpPoll)
}

/// How a trigger's call of a hosted server goes for a profile: its server,
/// its sign-in and its level, with the manifest's tool lists at that level
/// (`runtime.tier_tools`).
pub(crate) fn polled_server(entry: &Entry, profile: Option<&IntegrationProfileRow>, call: &pill_proto::integrations_exec::McpPollRun) -> Result<crate::mcp_proxy::RemotePlan, String> {
    let provider = profile.and_then(|p| p.provider.as_deref());
    let endpoints = entry.remote_mcp_endpoints(provider, &entry.kept_fields(profile))?;
    let server = call.server_id.as_deref().unwrap_or("default");
    let endpoint = crate::view_contracts::adapter::remote_endpoint(&endpoints, server).cloned().ok_or_else(|| format!("{} has no server `{server}`", entry.name()))?;
    let auth = remote_mcp_auth(entry, provider)?;
    let token_key = crate::remote_mcp::token_key(&entry.id, profile.map(|p| p.id.as_str()));
    let (read_only_tools, tier_tools) = crate::mcp_proxy::tier_lists(entry, call.tier);
    Ok(crate::mcp_proxy::RemotePlan { integration: entry.id.clone(), server_name: endpoint.name, url: endpoint.url, headers: endpoint.headers, token_key, tier: call.tier, auth, tool_most: usize::MAX, read_only_tools, tier_tools })
}

/// The run an `mcp_poll` trigger the manifest let through (`spec`) makes: one
/// read-only tool of the integration's server, at the level its place is
/// given, never more than its profile's own. A `stdio_mcp` server's runs on
/// the machine that keeps the profile, as a session of it is hosted there for
/// a thread at that level ([`plan_mcp_run_for_tier`]: the same program,
/// profile and sandbox, no word of anyone's); a hosted one's in this hub ([`HUB_TRIGGER_HOST`]).
fn plan_tool_run(entry: &Entry, spec: &pill_plugin::integration::TriggerSpec, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    let own = used.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let tier = effective_tier(entry, used.access.capability_tier.min(own)).ok_or_else(|| format!("{} offers no level as low as this place's", entry.name()))?;
    let mut call = entry.manifest.trigger_tool(spec, &trigger.params, trigger.match_filter.as_ref(), tier)?.ok_or_else(|| format!("`{}` calls no tool", spec.id))?;
    let (host, run) = match entry.manifest.runtime.mode {
        RuntimeMode::RemoteMcp => {
            polled_server(entry, used.profile.as_ref(), &call)?;
            call.profile = used.profile.as_ref().map(|p| p.id.clone());
            let profile = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
            (hub_trigger_host(), IntegrationRunSpec { integration_id: entry.id.clone(), profile, ..IntegrationRunSpec::default() })
        }
        _ => {
            let host = used.access.node_id.clone().ok_or_else(|| format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name()))?;
            // The server its level runs, where a level has one of its own: as
            // its machine is told to host it, word for word.
            (host, plan_mcp_run_for_tier(entry, used.profile.as_ref(), Some(tier))?)
        }
    };
    Ok((
        host,
        pill_proto::wire::IntegrationTriggerRun {
            run,
            integration_id: trigger.integration_id.clone(),
            profile_id: trigger.profile_id.clone(),
            trigger_id: trigger.trigger_id.clone(),
            kind: pill_proto::TriggerRunKind::McpPoll,
            poll_interval_secs: trigger.poll_every(spec.poll_interval_secs),
            cursor_field: spec.cursor_field.clone(),
            dedupe_key: spec.dedupe_key.clone(),
            cursor_epoch: cursor_epoch.to_owned(),
            items_path: spec.items_path.clone(),
            order: spec.order,
            empty_exit: None,
            params: trigger.params.clone(),
            // Whether or not one is set: its arguments name them all, and
            // those not set are left out where they are filled.
            param_specs: wire_params(spec),
            diff_fields: spec.diff_fields.clone(),
            match_filter: trigger.match_filter.clone(),
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: Some(call),
            how: spec.how(entry.manifest.retention.as_ref()),
        },
    ))
}

/// A trigger's parameters as its machine is told them: what each is held to,
/// without its description.
fn wire_params(spec: &pill_plugin::integration::TriggerSpec) -> std::collections::BTreeMap<String, pill_proto::integrations_exec::TriggerParamSpec> {
    spec.params.iter().map(|(name, spec)| (name.clone(), pill_proto::integrations_exec::TriggerParamSpec { description: String::new(), ..spec.clone() })).collect()
}

/// [`plan_trigger`] for a thread's live subscription
/// (`integration_subscribe`): one that is `subscription_only` too, since a
/// subscription ends by itself, and one whose words its manifest names among
/// its read-only commands at a read-only grant, as the thread's own call of
/// them (`integration_exec`) would run. Every other check is the same. Never
/// a routine's or a View's. `os_of`: the system of the machine it runs on, in
/// that machine's words.
pub fn plan_subscription_trigger<'a>(entry: &Entry, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str, os_of: impl FnOnce(&NodeId) -> Option<&'a str>) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    let (spec, args) = entry.manifest.plan_subscription_trigger(&trigger.trigger_id, &trigger.params, trigger.match_filter.as_ref())?;
    let (host, run) = plan_trigger_run(entry, spec, args.clone(), trigger, used, cursor_epoch)?;
    // A tool's arguments are no words of a program's: each parameter's value
    // was held to name no such path as it was checked.
    if run.mcp.is_some() {
        return Ok((host, run));
    }
    // No one approved its parameters, as the owner does a routine's: they
    // name no path outside the run's own folder, as a call's words from
    // elsewhere may not, whether or not the run itself is held in one.
    // Nor its standard input: it is given none.
    proxied_path_check_for_os(&IntegrationRunSpec { argv: args, proxied: true, disallow_stdin: true, ..run.run.clone() }, os_of(&host))?;
    Ok((host, run))
}

/// Whether a trigger's command (`args`) runs at the level its place is
/// `granted`, on a profile of its own level, or why not.
///
/// The manifest's own words, but for a parameter's value (which its manifest
/// holds to a flag's value or a pattern, so it names no subcommand), never a
/// caller's (as its probe and sign-in check are): held to the levels it offers
/// and the read-only rule, but not to a level's list (`tier_subcommands`),
/// which names what a caller may run. GitLab's read-only list leaves out
/// `api`, which its pinned read-only polls run (`#20329` Review 1 P2-1). One
/// such a list does name runs at that level, as a call of the same words would.
fn trigger_level_allows(entry: &Entry, profile: Option<&IntegrationProfileRow>, granted: CapabilityTier, args: &[String]) -> Result<(), String> {
    let own = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let allows = |rules: &IntegrationTierRules| tier_allows_offered(rules, &entry.offered_tiers(), granted, own, args);
    allows(&IntegrationTierRules::default()).or_else(|_| allows(&entry.tier_rules()))
}

/// Whether a thread given `granted` on a profile may subscribe to a trigger,
/// as far as its level goes: a command's as [`plan_trigger_run`] holds it, its
/// parameters not yet set; an MCP server's tool, which only reads, at any.
pub(super) fn subscribable_at(entry: &Entry, spec: &pill_plugin::integration::TriggerSpec, profile: Option<&IntegrationProfileRow>, granted: CapabilityTier) -> bool {
    spec.kind == pill_plugin::integration::TriggerKind::McpPoll || trigger_level_allows(entry, profile, granted, &spec.command_args).is_ok()
}

/// The run a trigger the manifest let through (`spec`, its words `args`)
/// makes, held to every check a call's words are.
fn plan_trigger_run(entry: &Entry, spec: &pill_plugin::integration::TriggerSpec, args: Vec<String>, trigger: &pill_proto::IntegrationTriggerWatch, used: &RoutineUse, cursor_epoch: &str) -> Result<(NodeId, pill_proto::wire::IntegrationTriggerRun), String> {
    if spec.kind == pill_plugin::integration::TriggerKind::McpPoll {
        return plan_tool_run(entry, spec, trigger, used, cursor_epoch);
    }
    let slug = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    // At the level its place is given: a level's own blocked flags hold.
    let tier = effective_tier(entry, used.access.capability_tier).unwrap_or(used.access.capability_tier);
    let mut run = plan_profile(entry, used.profile.as_ref(), plan_run_for_tier(entry, &slug, tier, &args)?)?;
    trigger_level_allows(entry, used.profile.as_ref(), used.access.capability_tier, &args)?;
    bound_args(&run, &args)?;
    run.proxied = trigger_confined(entry);
    // One that sets a parameter goes as its manifest wrote it, for the node
    // to check and fill again; one that sets none goes with those words
    // already left out, as a trigger always has. A value within a query or a
    // JSON argument is always the node's to fill: the cursor put in here as
    // its placeholder would be filled there as plain text.
    let mut param_specs = std::collections::BTreeMap::new();
    if !trigger.params.is_empty() || spec.fills_structured() {
        run.argv = spec.command_args.clone();
        param_specs = wire_params(spec);
    }
    let host = used.access.node_id.clone().ok_or_else(|| format!("no machine keeps {}: the owner picks one in Settings, Integrations", entry.name()))?;
    let kind = match spec.kind {
        pill_plugin::integration::TriggerKind::Stream => pill_proto::TriggerRunKind::Stream,
        pill_plugin::integration::TriggerKind::Poll => pill_proto::TriggerRunKind::Poll,
        pill_plugin::integration::TriggerKind::McpPoll => pill_proto::TriggerRunKind::McpPoll,
    };
    Ok((
        host,
        pill_proto::wire::IntegrationTriggerRun {
            run,
            integration_id: trigger.integration_id.clone(),
            profile_id: trigger.profile_id.clone(),
            trigger_id: trigger.trigger_id.clone(),
            kind,
            poll_interval_secs: trigger.poll_every(spec.poll_interval_secs),
            cursor_field: spec.cursor_field.clone(),
            dedupe_key: spec.dedupe_key.clone(),
            cursor_epoch: cursor_epoch.to_owned(),
            // How a poll's page is read: the manifest's words, as they are
            // (a stream takes neither; the manifest's check holds it so).
            items_path: spec.items_path.clone(),
            order: spec.order,
            empty_exit: spec.empty_exit.clone(),
            params: trigger.params.clone(),
            param_specs,
            diff_fields: spec.diff_fields.clone(),
            match_filter: trigger.match_filter.clone(),
            // One alone, until the hub finds others listen to the same
            // (`crate::routines`).
            shared: false,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: None,
            how: spec.how(entry.manifest.retention.as_ref()),
        },
    ))
}

/// Whether an integration's triggers run in their host's own sandbox: a
/// program's by the one rule an MCP server's sessions are held to
/// ([`mcp_confined`]), so yes, unless its manifest says it needs what is the
/// host's own and the sandbox denies: a machine's or a Mac's own
/// (`runtime.execution_locality`), files of the host's
/// (`permissions.files`) or an OS permission
/// (`permissions.os_permissions`). A hosted one's, which no machine runs,
/// in none.
pub fn trigger_confined(entry: &Entry) -> bool {
    match entry.manifest.runtime.mode {
        RuntimeMode::Cli | RuntimeMode::StdioMcp => mcp_confined(entry),
        RuntimeMode::RemoteMcp => false,
    }
}

/// The level a gate's integration call runs at: as it says, else the
/// least that lets it run (read-only where its manifest names read-only
/// commands that hold it, and passes no flag blocked at read-only alone,
/// by its exact name or, where the manifest normalizes them, by another
/// spelling or, where it reads older `argparse` clusters, after `=`, as
/// [`plan_program`] reads it), held by the caller to its
/// place's grant.
pub fn routine_poll_tier(entry: &Entry, own: CapabilityTier, granted: CapabilityTier, said: Option<CapabilityTier>, args: &[String]) -> CapabilityTier {
    if let Some(tier) = said {
        return tier;
    }
    let (rules, offered) = (entry.tier_rules(), entry.offered_tiers());
    let (fixed, after) = pinned_split(entry.manifest.runtime.command().trim(), &[], &entry.manifest.runtime.args);
    [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]
        .into_iter()
        .filter(|tier| *tier <= granted)
        .find(|tier| tier_allows_offered(&rules, &offered, *tier, own, args).is_ok() && flags_pass_at(entry, *tier, &fixed, after, args))
        .unwrap_or(granted)
}

/// The run a gate's integration call makes (`integration_poll`), and the
/// node that keeps its profile: held to every check an agent's call is,
/// at the level it asks (never above its place's), and run from the
/// gate's node only where the integration may be reached from another
/// machine (`proxy_allowed`), contained there as any such call is.
pub fn plan_routine_poll(entry: &Entry, poll: &pill_proto::IntegrationPollSpec, used: &RoutineUse, gate_node: &NodeId) -> Result<(NodeId, IntegrationRunSpec), String> {
    let slug = used.profile.as_ref().map_or_else(|| DEFAULT_PROFILE.to_owned(), |p| p.slug.clone());
    let offered = entry.offered_tiers();
    let own_tier = used.profile.as_ref().map_or(CapabilityTier::Admin, |p| p.capability_tier);
    let proxy_allowed = used.owner_proxy.unwrap_or_else(|| entry.proxy_allowed());
    let host = hosting_node(entry, proxy_allowed, &used.access, Some(&EffectiveRuntime::Node { node: gate_node.clone() }))?;
    // A gate on another machine than the host calls from elsewhere: held
    // down as an agent's call from there is (`runtime.proxy_max_tier`).
    let proxied = &host != gate_node;
    let granted = proxy_granted(entry, used.access.capability_tier, proxied);
    let wanted = routine_poll_tier(entry, own_tier, granted, poll.tier, &poll.args);
    // At the level it asks: a level's own blocked flags hold.
    let tier = effective_tier(entry, wanted).unwrap_or(wanted);
    let mut run = plan_profile(entry, used.profile.as_ref(), plan_run_held(entry, &slug, used.access.capability_tier, granted, tier, &poll.args)?)?;
    if wanted > granted {
        let place = if granted < used.access.capability_tier { "a gate on another machine than the one that keeps it may run" } else { "this routine's place is given" };
        return Err(format!("it asks the {} level, and {place} {}", wanted.as_str().replace('_', "-"), granted.as_str().replace('_', "-")));
    }
    tier_allows_offered(&entry.tier_rules(), &offered, wanted, own_tier, &poll.args).map_err(|why| proxy_clamp_said(entry, used.access.capability_tier, granted, why))?;
    bound_args(&run, &poll.args)?;
    run.proxied = proxied;
    // It is given no standard input, so none of its words may name it, here
    // or on the node.
    run.disallow_stdin = true;
    // A gate on another machine is a caller elsewhere: held to its own
    // folder before the hub sends the call, as an agent's is.
    proxied_path_check(&run)?;
    Ok((host, run))
}

/// A routine's integration trigger and gate call, held to the catalog's
/// manifests before the record reads them: the integration is known, its
/// trigger is one of its own, a filter script only where it takes one, and
/// what each runs
/// passes the manifest's blocked subcommands and flags. Who may use the
/// profile is the record's to say ([`ROUTINE_NOT_GIVEN`]), with nothing of
/// the catalog said first.
pub fn check_routine_in(catalog: &Catalog, when: &pill_proto::RoutineWhen, gate: Option<&pill_proto::RoutineGate>) -> Result<(), String> {
    if let Some(trigger) = when.integration_trigger() {
        trigger.validate()?;
        let entry = catalog.get(&trigger.integration_id).ok_or_else(|| format!("no integration `{}` in the catalog", trigger.integration_id))?;
        let spec = entry.manifest.routine_trigger(&trigger.trigger_id, trigger.poll_interval_secs, gate.is_some())?;
        let args = entry.manifest.trigger_args(spec, &trigger.params, trigger.match_filter.as_ref())?;
        // One that calls an MCP server's tool runs no words.
        if entry.manifest.trigger_tool(spec, &trigger.params, trigger.match_filter.as_ref(), CapabilityTier::ReadOnly)?.is_some() {
            return check_gate_poll_in(catalog, gate);
        }
        // Its place's level is the record's to say: held here to what holds
        // at every level, and to its level's own flags once it is planned.
        plan_run_for_tier(entry, DEFAULT_PROFILE, CapabilityTier::Admin, &args)?;
    }
    check_gate_poll_in(catalog, gate)
}

fn check_gate_poll_in(catalog: &Catalog, gate: Option<&pill_proto::RoutineGate>) -> Result<(), String> {
    if let Some(poll) = gate.and_then(|gate| gate.integration_poll.as_ref()) {
        poll.validate()?;
        let entry = catalog.get(&poll.integration_id).ok_or_else(|| format!("no integration `{}` in the catalog", poll.integration_id))?;
        plan_run_for_tier(entry, DEFAULT_PROFILE, poll.tier.unwrap_or(CapabilityTier::Admin), &poll.args)?;
        if let Some(tier) = poll.tier {
            tier_ok_in(catalog, &poll.integration_id, tier).map_err(|refused| refused.to_string())?;
        }
    }
    Ok(())
}

/// A routine's making, proposal or change, held to the catalog
/// ([`check_routine_in`]) as it would be after the change, whoever sends
/// it.
pub async fn check_routine_command(way: &WayIn, command: &Command) -> Result<(), Rejected> {
    // Each routine a bundle proposes is held to the catalog as
    // `routine.propose` is: a bundle never carries one past it.
    if let Command::SettingsPropose(bundle) = command {
        for each in &bundle.changes {
            if let pill_proto::command::ProposedChange::RoutinePropose(create) = &each.change {
                if create.when.integration_trigger().is_some() || create.gate.as_ref().is_some_and(|gate| gate.integration_poll.is_some()) {
                    tool_trigger_offered(way, catalog(), &create.when)?;
                    check_routine_in(catalog(), &create.when, create.gate.as_ref()).map_err(Rejected::invalid)?;
                }
            }
        }
        return Ok(());
    }
    let (when, gate) = match command {
        Command::RoutineCreate(create) | Command::RoutinePropose(create) => (create.when.clone(), create.gate.clone()),
        Command::RoutineUpdate(update) if update.when.is_some() || update.gate.is_some() => {
            let id = update.routine.clone();
            let row = way.record.read_fast(move |store| store.find::<pill_proto::Routine>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            // One not there is the record's to refuse.
            let Some(row) = row else { return Ok(()) };
            (update.when.clone().unwrap_or(row.when), update.gate.clone().unwrap_or(row.gate))
        }
        _ => return Ok(()),
    };
    if when.integration_trigger().is_none() && gate.as_ref().is_none_or(|gate| gate.integration_poll.is_none()) {
        return Ok(());
    }
    // The built-ins and the owner's approved plugins: a routine is never set
    // off one in test.
    let known = way.custom_plugins.for_agents();
    tool_trigger_offered(way, &known, &when)?;
    check_routine_in(&known, &when, gate.as_ref()).map_err(Rejected::invalid)
}

/// Refuses a routine set off by a trigger that calls an MCP server's tool,
/// where this hub runs none ([`MCP_TRIGGERS_NOT_OFFERED`]).
fn tool_trigger_offered(way: &WayIn, catalog: &Catalog, when: &pill_proto::RoutineWhen) -> Result<(), Rejected> {
    let asked = when.integration_trigger().is_some_and(|trigger| catalog.get(&trigger.integration_id).is_some_and(|entry| polls_a_tool(entry, &trigger.trigger_id)));
    if asked && !way.offers_feature(pill_proto::wire::INTEGRATION_MCP_TRIGGERS_FEATURE) {
        return Err(Rejected::invalid(MCP_TRIGGERS_NOT_OFFERED));
    }
    Ok(())
}
