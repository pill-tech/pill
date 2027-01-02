//! The reads of accounts and places (`pill_proto::reads`): what a thread
//! sees of the model accounts and their limits, and of where work runs,
//! before it changes them with their commands. They change nothing. A
//! thread sees only the accounts and places whose reach covers it, as
//! itself and as its root; the member sees every one, with its reach.
//!
//! And the sign-ins' upkeep ([`renewing`]): every 5 minutes, each sign-in
//! the hub holds whose token lapses within 30 minutes is renewed ahead of
//! time, so an idle account stays ready (its limits are read with it). One
//! its provider refuses for good needs signing in again, and the record
//! says so. Sign-in flows that lapsed are let go of.

use pill_proto::{Account, Actor, Node, NodeId, Place, Reaching, PlaceKind, Thread, Where, Workspace, WORKSPACE_KEY};
use pill_record::RecordStore;
use serde_json::{json, Value};

use crate::record::Record;

/// What a caller sees of the accounts and places: a thread only those
/// whose reach covers it (a place that takes no thread has no reach), the
/// member every one. And the nodes some place runs on, read from every
/// place before they are kept to the caller: a node claimed by a place out
/// of its reach is never shown to it as a node no place has.
pub fn kept_to(reaching: Option<&Reaching>, mut accounts: Vec<Account>, mut places: Vec<Place>) -> (Vec<Account>, Vec<Place>, Vec<NodeId>) {
    let claimed: Vec<NodeId> = places.iter().filter_map(|p| p.node.clone()).collect();
    if let Some(reaching) = reaching {
        accounts.retain(|a| reaching.covers(&a.reach));
        places.retain(|p| p.kind != PlaceKind::Node || reaching.covers(&p.reach));
    }
    (accounts, places, claimed)
}

/// A machine's Isolated VM as a caller sees it: the member every VM it
/// runs; a thread whether it can run one and how it is set, but never the
/// VMs it runs now, which name other threads, their compartments and their
/// titles.
pub fn vm_seen(node: &Node, member: bool) -> pill_proto::vm::MicroVm {
    let mut vm = pill_proto::vm::MicroVm::of(&node.vm, node.microvm.as_ref());
    if !member {
        vm.active_vms = Vec::new();
    }
    vm
}

/// A machine's computer use as a caller sees it: how the member set it and
/// what the node said of it. A thread is not told which threads hold or
/// wait for the desktop.
pub fn cua_seen(node: &Node, member: bool) -> serde_json::Value {
    let mut status = node.computer_use.clone();
    if let (false, Some(status)) = (member, status.as_mut()) {
        status.lease = Default::default();
    }
    serde_json::json!({ "settings": node.cua, "status": status })
}

/// The paired nodes no place runs on.
pub fn unclaimed<'a>(nodes: &'a [Node], claimed: &[NodeId]) -> Vec<&'a Node> {
    nodes.iter().filter(|n| !n.revoked && !claimed.contains(&n.id)).collect()
}

/// The workspace's routing as a caller sees it: a thread sees only the API
/// providers in its reach named in a family's route (`accounts` are the
/// ones it reaches, `reached`). Its `routing_status` is worked out from the
/// whole routing, over the accounts it reaches.
pub fn routing_seen(routing: &pill_proto::Routing, member: bool, reached: impl Fn(&str) -> bool) -> pill_proto::Routing {
    let mut seen = routing.clone();
    if !member {
        for auth in seen.harnesses.values_mut() {
            if auth.provider.as_deref().is_some_and(|name| !reached(name)) {
                auth.provider = None;
            }
        }
        // A multi-source harness's providers out of its reach go too.
        for sources in seen.harness_sources.values_mut() {
            sources.providers.retain(|name| reached(name));
        }
        // Each harness's choice of models on a provider out of its reach
        // goes too: it would name the provider.
        for sources in seen.harness_models.values_mut() {
            sources.retain(|source, _| pill_proto::api::api_source_provider(source).is_none_or(&reached));
        }
        seen.harness_models.retain(|_, sources| !sources.is_empty());
    }
    seen
}

/// Each multi-source harness's sources as a caller sees them
/// (`accounts.list`'s `harness_sources`), by harness id: what it runs on
/// now ([`pill_proto::api::effective_sources`]: `account`, `pill_router`,
/// API providers in order, and each as its source key in `sources`), and
/// whether the member chose them several at once (`several`) or they read
/// from its one auth. A thread sees no provider out of its reach
/// (`accounts` are those it reaches, as [`routing_seen`]).
pub fn harness_sources_seen(routing: &pill_proto::Routing, accounts: &[pill_proto::Account], member: bool) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for harness in pill_proto::api::MULTI_SOURCE_HARNESSES {
        let reached = |name: &str| member || accounts.iter().any(|a| a.name == name);
        let effective = pill_proto::api::effective_sources(harness, routing, accounts);
        let providers: Vec<String> = effective.iter().filter_map(|auth| auth.api()).filter(|name| reached(name)).map(str::to_owned).collect();
        let sources: Vec<String> = effective
            .iter()
            .filter(|auth| auth.api().is_none_or(reached))
            .filter_map(|auth| pill_proto::api::source_key_for_auth(harness, auth))
            .collect();
        out.insert(
            (*harness).to_owned(),
            json!({
                "account": effective.iter().any(|auth| matches!(auth, pill_proto::EffectiveAuth::Account { .. } | pill_proto::EffectiveAuth::NotSetUp)) && !pill_proto::api::api_only(harness),
                "pill_router": effective.contains(&pill_proto::EffectiveAuth::PillRouter),
                "providers": providers,
                "sources": sources,
                "several": pill_proto::api::chosen_sources(harness, routing).is_some(),
            }),
        );
    }
    out
}

#[cfg(test)]
mod routing_tests {
    use super::routing_seen;
    use pill_proto::{AuthMode, HarnessAuth, Routing};

    fn key(name: &str) -> pill_proto::Account {
        serde_json::from_value(serde_json::json!({
            "name": name, "provider": "api-custom", "kind": "key", "format": "chat", "address": "https://x.example",
            "state": "ok", "rev": 1, "created_rev": 1,
            "api": { "preset": "custom", "label": name, "wire": "openai_compatible" },
        }))
        .unwrap()
    }

    /// `accounts.list`'s `harness_sources`: each multi-source harness's
    /// sources, a thread seeing none of the providers out of its reach.
    #[test]
    fn a_thread_sees_only_the_sources_in_its_reach() {
        let mut routing = Routing::default();
        routing.harness_sources.insert("opencode".into(), pill_proto::api::MultiHarnessSources { account: true, pill_router: true, providers: vec!["Mine".into(), "Secret".into()] });
        routing.harnesses.insert("pi".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Mine".into()) });
        let all = vec![key("Mine"), key("Secret")];
        let member = super::harness_sources_seen(&routing, &all, true);
        assert_eq!(member["opencode"]["providers"], serde_json::json!(["Mine", "Secret"]));
        assert_eq!(member["opencode"]["sources"], serde_json::json!(["account", "pill_router", "api:Mine", "api:Secret"]));
        assert_eq!(member["opencode"]["several"], true);
        assert_eq!(member["pi"]["sources"], serde_json::json!(["api:Mine"]));
        assert_eq!(member["pi"]["several"], false);
        assert_eq!(member["pi"]["account"], false);
        // A thread reaching Mine alone.
        let thread = super::harness_sources_seen(&routing, &all[..1], false);
        assert_eq!(thread["opencode"]["providers"], serde_json::json!(["Mine"]));
        assert_eq!(thread["opencode"]["sources"], serde_json::json!(["account", "pill_router", "api:Mine"]));
        let seen = routing_seen(&routing, false, |name| name == "Mine");
        assert_eq!(seen.harness_sources["opencode"].providers, ["Mine"]);
    }

    #[test]
    fn a_thread_sees_only_the_api_providers_in_its_reach() {
        let mut routing = Routing::default();
        routing.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Mine".into()) });
        routing.harnesses.insert("pi".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Secret".into()) });
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        let reached = |name: &str| name == "Mine";
        let seen = routing_seen(&routing, false, reached);
        assert_eq!(seen.harnesses["opencode"].provider.as_deref(), Some("Mine"));
        assert_eq!(seen.harnesses["pi"], HarnessAuth { mode: AuthMode::Api, provider: None });
        assert_eq!(seen.harnesses["claude-code"].mode, AuthMode::Account);
        assert_eq!(routing_seen(&routing, true, reached), routing, "a member sees it all");
    }

    #[test]
    fn a_thread_sees_only_the_model_choices_on_providers_in_its_reach() {
        let mut routing = Routing::default();
        let on = |m: &str| [(m.to_owned(), true)].into_iter().collect::<std::collections::BTreeMap<_, _>>();
        routing.harness_models.entry("opencode".into()).or_default().insert("api:Mine".into(), on("a"));
        routing.harness_models.entry("opencode".into()).or_default().insert("api:Secret".into(), on("b"));
        routing.harness_models.entry("pi".into()).or_default().insert("api:Secret".into(), on("c"));
        routing.harness_models.entry("claude-code".into()).or_default().insert("account".into(), on("d"));
        routing.harness_models.entry("codex".into()).or_default().insert("pill_router".into(), on("e"));
        let reached = |name: &str| name == "Mine";
        let seen = routing_seen(&routing, false, reached);
        assert_eq!(seen.harness_models["opencode"].keys().collect::<Vec<_>>(), vec!["api:Mine"]);
        assert!(!seen.harness_models.contains_key("pi"), "a harness left with nothing seen is left out");
        assert!(seen.harness_models["claude-code"].contains_key("account"));
        assert!(seen.harness_models["codex"].contains_key("pill_router"));
        assert_eq!(routing_seen(&routing, true, reached), routing, "a member sees it all");
    }
}

/// A place's or node's skills and MCP servers as a caller is told them:
/// the member every one as it is; a thread one given to every thread, or
/// one given to projects it sees with only those named
/// ([`crate::reads::filter_node_tools`]). A thread with no sight read is
/// told none given to any project.
pub(crate) fn tools_seen(
    skills: &[pill_proto::NodeSkill],
    mcp_servers: &[pill_proto::McpServer],
    member: bool,
    sight: Option<&crate::reads::Sight>,
) -> (Vec<pill_proto::NodeSkill>, Vec<pill_proto::McpServer>) {
    if member {
        return (skills.to_vec(), mcp_servers.to_vec());
    }
    let sees = |p: &pill_proto::ProjectId| sight.is_some_and(|s| s.sees_project(p));
    (crate::reads::filter_node_tools(skills, sees, |s| &mut s.projects), crate::reads::filter_node_tools(mcp_servers, sees, |m| &mut m.projects))
}

/// The machines `reaching` reaches (`pill_proto::targets::machine_reaches`,
/// sealed compartments included), of every place: what a thread is told a
/// machine's remote commands of.
fn machines_reached(places: &[Place], nodes: &[Node], reaching: &Reaching) -> std::collections::HashSet<pill_proto::NodeId> {
    nodes.iter().filter(|n| n.is_machine() && pill_proto::targets::machine_reaches(&[], places, &n.id, Some(n), false, reaching)).map(|n| n.id.clone()).collect()
}

/// A machine's remote commands as the caller is told them: the member,
/// always (`reached` none); a thread, only for a machine its work reaches,
/// else nothing (`null`), never across a sealed wall.
fn remote_commands_seen(node: &Node, reached: Option<&std::collections::HashSet<pill_proto::NodeId>>) -> Value {
    match reached {
        None => json!(node.remote_commands),
        Some(reached) if reached.contains(&node.id) => json!(node.remote_commands),
        Some(_) => Value::Null,
    }
}

/// A move of the hub as a thread is told it: never its token, and where it
/// goes (`to`, `dest`) only where that is no machine kept from it (`told`).
pub(crate) fn hub_move_told(moving: &pill_proto::HubMove, told: impl Fn(&pill_proto::NodeId) -> bool) -> Value {
    let kept = matches!(&moving.dest, Some(pill_proto::places::MoveDest::Node { node }) if !told(node));
    let mut said = json!({ "since": moving.since, "keep_node": moving.keep_node, "old_node": moving.old_node });
    if !kept {
        said["to"] = json!(moving.to);
        said["dest"] = json!(moving.dest);
    }
    said
}

/// Does one of the two reads for a caller.
pub async fn read(record: &Record, name: &str, actor: &Actor, _now: pill_proto::Millis) -> Result<Value, String> {
    let caller = match actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    // The places' skills and MCP servers are told by the projects the
    // caller sees, so `places.list` reads its whole sight; `accounts.list`
    // reads its reach alone.
    let wants_sight = name == "places.list";
    let (rev, workspace, accounts, places, nodes, claimed, thread, sight, reached) = record
        .read(move |store| {
            let accounts = store.all::<Account>()?;
            let places = store.all::<Place>()?;
            let nodes = store.all::<Node>()?;
            let mut reaching = None;
            let mut sight = None;
            if let Some(id) = &caller {
                let Some(row) = store.find::<Thread>(id.as_str())? else {
                    return Ok((store.revision(), None, Vec::new(), Vec::new(), Vec::new(), Vec::new(), Some(false), None, None));
                };
                if wants_sight {
                    // Read in this one snapshot with the places and nodes.
                    // Its reach is the thread's as `crate::reach::reaching`
                    // has it: the same live threads, removed parents,
                    // projects and compartments, looked up the same way.
                    let seen = crate::reads::sight_of(store, row)?;
                    let Some(mine) = seen.reaching.clone() else {
                        return Err(pill_record::StoreError::Other("the calling thread's reach could not be read".into()));
                    };
                    reaching = Some(mine);
                    sight = Some(seen);
                } else {
                    reaching = Some(crate::reach::reaching(store, &row)?);
                }
            }
            let thread = reaching.is_some().then_some(true);
            // The machines a calling thread's work reaches, read over every
            // place (sealed compartments included), before they are kept
            // to its reach: what it is told of a machine's remote commands.
            let reached = reaching.as_ref().map(|mine| machines_reached(&places, &nodes, mine));
            // A machine its work does not reach is not there for it, by its
            // name, its state or as the hub's own.
            let (accounts, mut places, claimed) = kept_to(reaching.as_ref(), accounts, places);
            let nodes: Vec<Node> = match &caller {
                Some(id) => {
                    let told = match store.find::<Thread>(id.as_str())? {
                        Some(row) => crate::targets::machines_reached(store, &row)?,
                        None => Default::default(),
                    };
                    // Nor is its place, which names it (a thread in an
                    // Isolated VM is told of none).
                    places.retain(|p| !nodes.iter().any(|n| !n.revoked && p.node.as_ref() == Some(&n.id) && !told.contains(&n.id)));
                    nodes.into_iter().filter(|n| told.contains(&n.id)).collect()
                }
                None => nodes,
            };
            Ok((store.revision(), store.find::<Workspace>(WORKSPACE_KEY)?, accounts, places, nodes, claimed, thread, sight, reached))
        })
        .await
        .map_err(|err| err.to_string())?;
    if thread == Some(false) {
        return Err("the calling thread does not exist".into());
    }
    let member = thread.is_none();
    let routing = workspace.as_ref().map(|w| json!(routing_seen(&w.routing, member, |name| accounts.iter().any(|a| a.name == name)))).unwrap_or(Value::Null);
    match name {
        "accounts.list" => {
            let list: Vec<Value> = accounts
                .iter()
                .map(|a| {
                    json!({
                        "name": a.name,
                        "provider": a.provider,
                        "kind": a.kind,
                        "plan": a.plan,
                        "format": a.format,
                        "address": a.address,
                        "credential": a.credential,
                        "state": a.state,
                        "models": a.models,
                        "windows": a.windows,
                        "saved_resets": a.saved_resets,
                        "billed_by_use": a.billed_by_use,
                        // Leased from pill-router's grant broker: no sign-in
                        // of its own. Never the broker's address or key.
                        "leased": a.leased,
                        "reach": member.then(|| json!(a.reach)),
                        // An API provider's preset, label, wire, linked
                        // harnesses and how its key fared: never the key.
                        "api": a.api,
                        // Its models as a catalog: where each came from,
                        // on or off, what it can do, and the last look.
                        "model_source": if a.api.is_some() || a.kind == pill_proto::AccountKind::Key { pill_proto::ModelSource::Custom } else { pill_proto::catalog::provider_model_source(&a.provider) },
                        "catalog": catalog_view(a),
                    })
                })
                .collect();
            // How each harness is signed in now: its own account, an API
            // provider, or not yet.
            let harness_rows = record.read(|store| store.all::<pill_proto::Harness>()).await.map_err(|err| err.to_string())?;
            let mut harness_ids: Vec<String> = harness_rows.iter().map(|h| pill_proto::api::harness_id(&h.name)).collect();
            harness_ids.extend(pill_proto::api::ACCOUNT_HARNESSES.iter().map(|k| k.harness.to_owned()));
            harness_ids.sort();
            harness_ids.dedup();
            let routing_now = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
            let harness_auth: std::collections::BTreeMap<String, pill_proto::EffectiveAuth> = harness_ids
                .into_iter()
                .map(|h| {
                    let mut auth = pill_proto::api::harness_auth(&h, &routing_now, &accounts);
                    // A thread sees no provider out of its reach by name.
                    if let pill_proto::EffectiveAuth::Api { provider } = &mut auth {
                        if !member && provider.as_deref().is_some_and(|name| !accounts.iter().any(|a| a.name == name)) {
                            *provider = None;
                        }
                    }
                    (h, auth)
                })
                .collect();
            // The model Naming and Memory run on for each family, from the
            // explicit map (never guessed), and the default model for any
            // other harness; each at the effort for its use.
            let efforts: std::collections::BTreeMap<String, Vec<String>> = record
                .read(|store| store.all::<pill_proto::Model>())
                .await
                .map_err(|err| err.to_string())?
                .into_iter()
                .map(|m| (m.name, m.efforts))
                .collect();
            // In the order Naming and Memory try them, each usable exactly
            // as they find it (`decisions::job_account_eligible`): a working
            // subscription or key alike, so what Settings shows in use is
            // what runs.
            let mut catalogs: Vec<(&Account, pill_proto::Catalog)> = accounts.iter().map(|a| (a, catalog_view(a))).collect();
            catalogs.sort_by_key(|(a, _)| (a.billed_by_use, a.name.clone()));
            let auto_accounts: Vec<pill_proto::catalog::AutoAccount<'_>> = catalogs
                .iter()
                .map(|(a, c)| pill_proto::catalog::AutoAccount {
                    name: &a.name,
                    provider: &a.provider,
                    usable: crate::decisions::job_account_eligible(a),
                    catalog: c,
                })
                .collect();
            let default = workspace.as_ref().and_then(|w| w.default_model.clone());
            let efforts_of = |model: &str| efforts.get(model).cloned().unwrap_or_default();
            let auto = |use_: pill_proto::AutoUse| {
                let mut by = serde_json::Map::new();
                for (family, _) in pill_proto::catalog::SMALL_MODEL_MAP {
                    by.insert((*family).to_owned(), json!(pill_proto::catalog::auto_model(use_, Some(family), &auto_accounts, &efforts_of, default.as_ref())));
                }
                by.insert("fallback".into(), json!(pill_proto::catalog::auto_model(use_, None, &auto_accounts, &efforts_of, default.as_ref())));
                Value::Object(by)
            };
            let auto_models = json!({
                "map": pill_proto::catalog::SMALL_MODEL_MAP.iter().map(|(f, m)| ((*f).to_owned(), *m)).collect::<std::collections::BTreeMap<_, _>>(),
                "efforts": { "naming": pill_proto::catalog::NAMING_EFFORT, "memory": pill_proto::catalog::MEMORY_EFFORT },
                "naming": auto(pill_proto::AutoUse::Naming),
                "memory": auto(pill_proto::AutoUse::Memory),
            });
            // The workspace's pill-router: its address, on or off, whether
            // the hub holds its key (never the key), how it answered and
            // what it routes. Its address is no secret, as an account's is
            // not.
            let pill_router = workspace.as_ref().and_then(|w| w.pill_router.as_ref()).map(|pr| json!(pr));
            let harness_sources = harness_sources_seen(&routing_now, &accounts, member);
            Ok(json!({ "rev": rev, "routing": routing, "accounts": list, "harness_auth": harness_auth, "harness_sources": harness_sources, "pill_router": pill_router, "auto_models": auto_models }))
        }
        "places.list" => {
            let hub = places.iter().find(|p| p.kind == PlaceKind::Hub);
            let hub_node = places.iter().find(|p| p.kind == PlaceKind::Node && p.location == Where::Here);
            // One machine is one row: a paired node a place runs its threads
            // on is that place, with the place's skills and MCP servers.
            // A thread is told only the skills and MCP servers given to
            // every thread or to a project it sees, naming only those.
            let sight = sight.as_ref();
            let place = |p: &Place| {
                let node = p.node.as_ref().and_then(|id| nodes.iter().find(|n| &n.id == id && !n.revoked));
                let (skills, mcp_servers) = tools_seen(&p.skills, &p.mcp_servers, member, sight);
                json!({
                    "id": p.id, "name": p.name, "kind": p.kind, "where": p.location, "state": p.state,
                    "at_once": p.at_once,
                    "runs_threads": p.kind.takes_threads() && p.state != pill_proto::PlaceState::Off,
                    "skills": skills, "mcp_servers": mcp_servers,
                    "node": p.node, "last_seen": node.and_then(|n| n.last_seen),
                    "region": p.region,
                    "reach": member.then(|| json!(p.reach)),
                })
            };
            let ws = workspace.as_ref();
            Ok(json!({
                "rev": rev,
                "hub": hub.map(|h| json!({ "id": h.id, "name": h.name, "runs_threads": false })),
                // The hub's machine as it found it (never where it is one
                // the calling thread's work does not reach), and whether it
                // coordinates work. How screens reach it is the member's.
                "hub_host": ws.filter(|w| member || w.local_node.as_ref().is_none_or(|local| nodes.iter().any(|n| &n.id == local))).and_then(|w| w.hub_host.clone()),
                "hub_state": ws.map(|w| w.hub_state),
                "connection": ws.filter(|_| member).map(|w| json!(w.connection)),
                "sandbox_providers": ws.filter(|_| member).map(|w| json!(w.sandbox_providers)),
                // The integrated providers, each with whether its plugin is
                // installed on the hub's machine (on its PATH).
                "integrated_sandbox_providers": member.then(crate::sandboxes::integrated),
                // Every paired machine: its name, its system and whether it
                // takes work, as it said and as it was set.
                // A node a sandbox provider started is that provider's, not
                // a machine: it is counted under its provider.
                // An Agent-Managed server is none either: it is listed under
                // its integration (`agent_managed_sandboxes`).
                "machines": nodes.iter().filter(|n| n.is_machine()).map(|n| json!({
                    "id": n.id, "name": n.name, "os": n.os, "state": n.state, "last_seen": n.last_seen,
                    "hub": ws.and_then(|w| w.local_node.as_ref()) == Some(&n.id),
                    // Its Isolated VM: what it said, under the member's settings.
                    "microvm": vm_seen(n, member),
                    // Who may use its Isolated VM, when set apart from the
                    // machine's place (none: the machine's). The member's.
                    "vm_reach": if member { json!(n.vm_reach) } else { Value::Null },
                    // Its computer use: the member's settings, and what it said.
                    "computer_use": cua_seen(n, member),
                    // Whether threads at other places may run commands on
                    // it (`node_remote_commands_configure`): the member's,
                    // and a thread's only for a machine its work reaches.
                    "remote_commands": remote_commands_seen(n, reached.as_ref()),
                })).collect::<Vec<_>>(),
                "sandbox_nodes": member.then(|| nodes.iter().filter(|n| !n.revoked && n.sandbox.is_some()).map(|n| json!({ "id": n.id, "name": n.name, "provider": n.sandbox, "state": n.state })).collect::<Vec<_>>()),
                // A machine it names is told only where the caller is told
                // of that machine.
                "default_target": ws.and_then(|w| w.default_target.clone()).filter(|target| member || target.node().is_none_or(|node| nodes.iter().any(|n| &n.id == node))),
                "hub_node": hub_node.map(place),
                "hub_move": workspace.as_ref().and_then(|w| w.hub_move.as_ref()).map(|m| if member { json!(m) } else { hub_move_told(m, |node| nodes.iter().any(|n| &n.id == node)) }),
                "places": places.iter().map(place).collect::<Vec<_>>(),
                "local_node": workspace.as_ref().and_then(|w| w.local_node.clone()).filter(|local| member || nodes.iter().any(|n| &n.id == local)),
                // `carries` is told as it is only because the record never
                // holds what a node carries: a node's row is only ever
                // written with `Carries::default()`, and what it reports
                // stays in memory (`NodeNow`). Were it ever kept in the
                // record, its bare skill and tool server names would have to
                // be scrubbed here and in `reads.rs` (`C::Nodes`) the way
                // `skills` and `mcp_servers` are.
                "nodes": unclaimed(&nodes, &claimed).into_iter().map(|n| {
                    let (skills, mcp_servers) = tools_seen(&n.skills, &n.mcp_servers, member, sight);
                    json!({
                        "id": n.id, "name": n.name, "last_seen": n.last_seen,
                        "skills": skills, "mcp_servers": mcp_servers, "carries": n.carries,
                    })
                }).collect::<Vec<_>>(),
            }))
        }
        other => Err(format!("`{other}` is not one of the reads")),
    }
}

/// How often the sign-ins are looked at.
pub const RENEW_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// A token that lapses within this long is renewed ahead of time.
pub const RENEW_WITHIN_MS: pill_proto::Millis = 30 * 60_000;

/// Renews the sign-ins the hub holds ahead of time, for good.
pub fn renewing(feed: std::sync::Arc<crate::gateway::Feed>, clock: std::sync::Arc<dyn crate::clock::Clock>, every: std::time::Duration) -> tokio::task::JoinHandle<()> {
    #[cfg(test)]
    let looking = feed.renewer().looking.clone();
    tokio::spawn(async move {
        #[cfg(test)]
        let _looking = looking;
        let mut ticker = tokio::time::interval(every);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            renew_due(&feed, &*clock).await;
            forget_lapsed_flows(feed.keys(), clock.now());
        }
    })
}

/// Removes what a hub that stopped left of its transfers, and is done with it
/// before it returns: called before anything here can ask for one
/// ([`crate::git_handoff::clear_left_at_start`]).
pub async fn handoffs_left_cleared(data: std::path::PathBuf) {
    if let Err(err) = tokio::task::spawn_blocking(move || crate::git_handoff::clear_left_at_start(&data)).await {
        eprintln!("pill-hub: what an earlier start left of its transfers was not removed: {err}");
    }
}

/// Sweeps the hub's kept branch handoffs ([`crate::git_handoff`]) every
/// hour: each past its 14 days goes, with its bundle, and anything a
/// transfer left on the way; and git cleans up its caches of origin.
pub fn handoffs_sweeping(data: std::path::PathBuf, clock: std::sync::Arc<dyn crate::clock::Clock>) -> tokio::task::JoinHandle<()> {
    crate::git_handoff::sweeping(data, clock, crate::git_handoff::SWEEP_EVERY)
}

/// One look: every held sign-in close to lapsing that the hub renews
/// ([`renews`]: up, not leased, and run on by an added harness) is renewed.
pub async fn renew_due(feed: &crate::gateway::Feed, clock: &dyn crate::clock::Clock) {
    use pill_gateway::hub::{Accounts, CredentialError, Learned};
    let accounts = feed.accounts_now();
    for account in accounts.iter().filter(|a| renews(a)) {
        warn_of_lapse(feed, account, clock.now());
        match feed.renew_ahead(account, RENEW_WITHIN_MS).await {
            Ok(_) => {}
            Err(CredentialError::SignIn(cause)) => {
                feed.learned(&account.name, Learned::SignIn { cause }, clock.now()).await;
            }
            // Tried again at the next look.
            Err(CredentialError::Later(_)) => {}
        }
    }
}

/// Whether the hub renews a sign-in it holds ahead of time (and says when
/// one that cannot be renewed lapses): one that is up (ok or limited), not
/// leased from the grant broker (which holds nothing to renew), and that an
/// added harness runs on ([`pill_proto::AccountView::sign_in_in_use`]). One
/// switched off, one needing signing in, and one whose harnesses are all on
/// pill-router or an API provider are left alone, so the hub never races
/// pill-router for a single-use refresh token nor asks to sign in again.
pub(crate) fn renews(a: &pill_gateway::hub::AccountView) -> bool {
    a.kind == pill_proto::AccountKind::SignIn && matches!(a.state, pill_proto::AccountState::Ok | pill_proto::AccountState::Limited) && !a.leased && a.sign_in_in_use()
}

/// A sign-in that cannot be renewed (Muse Code's) is said to lapse this
/// long ahead.
pub const LAPSE_NOTICE_MS: pill_proto::Millis = 3 * 24 * 60 * 60_000;

/// Says, once a day, that a held sign-in that cannot be renewed lapses
/// soon (Muse Code's: Meta renews nothing), so it can be signed in again
/// before its turns stop. At its lapse it needs signing in again
/// ([`crate::gateway::Feed::renew_ahead`]), and what its nodes hold is
/// taken back. Nothing of the sign-in but its account's name and when.
/// Whether it was said now: false where it lapses later (or has), cannot
/// be renewed is not so, or it was said already today.
pub(crate) fn warn_of_lapse(feed: &crate::gateway::Feed, account: &pill_gateway::hub::AccountView, now: pill_proto::Millis) -> bool {
    static SAID: std::sync::Mutex<Option<std::collections::HashMap<String, i64>>> = std::sync::Mutex::new(None);
    let Some((held, _)) = feed.held_of(account) else { return false };
    let Some(at) = held.expires_at.filter(|_| !held.renewable() && held.api_key.is_some()) else { return false };
    let left = at - now;
    if left <= 0 || left > LAPSE_NOTICE_MS {
        return false;
    }
    let day = now / (24 * 60 * 60_000);
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let said = said.get_or_insert_with(Default::default);
    if said.get(&account.credential) == Some(&day) {
        return false;
    }
    said.insert(account.credential.clone(), day);
    let days = (left + 24 * 60 * 60_000 - 1) / (24 * 60 * 60_000);
    eprintln!("pill-hub: the sign-in of `{}` lapses in {days} day(s) and cannot be renewed: sign it in again in Settings → Harnesses before then", account.name);
    true
}

/// Lets go of sign-in flows (`signin:<account>`) that lapsed.
pub fn forget_lapsed_flows(keys: &crate::keys::Keys, now: pill_proto::Millis) {
    for (name, _) in keys.secret_names() {
        if !name.starts_with(crate::oauth::FLOW_PREFIX) {
            continue;
        }
        let lapsed = keys
            .secret(&name)
            .and_then(|(value, _)| serde_json::from_str::<crate::oauth::Flow>(&value).ok())
            .is_none_or(|flow| flow.lapses_at <= now);
        if lapsed {
            let _ = keys.drop_secret(&name);
        }
    }
}


/// An account's catalog as read: its own, or for one of old its models as
/// one, so every account reads the same.
pub(crate) fn catalog_view(a: &pill_proto::Account) -> pill_proto::Catalog {
    if !a.catalog.models.is_empty() {
        return a.catalog.clone();
    }
    let source = if a.api.is_some() || a.kind == pill_proto::AccountKind::Key { pill_proto::ModelSource::Custom } else { pill_proto::catalog::provider_model_source(&a.provider) };
    let mut catalog = pill_proto::Catalog::seeded(&a.models, source, &a.format);
    catalog.discovery = a.catalog.discovery.clone();
    catalog
}

#[cfg(test)]
mod flow_tests {
    use super::*;

    /// A Muse Code sign-in (Meta renews nothing) is said to lapse once a day
    /// in the three days before it does; never earlier, after, or for a
    /// sign-in that renews itself.
    #[test]
    fn a_sign_in_that_cannot_be_renewed_is_said_to_lapse_once_a_day() {
        const DAY: pill_proto::Millis = 24 * 60 * 60_000;
        let at = 1_800_000_000_000 / DAY * DAY;
        let dir = std::env::temp_dir().join(format!("pill-upkeep-lapse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = std::sync::Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let mut held = crate::signed_in::Held::from_secret("meta-oidc");
        held.expires_at = Some(at + 3 * DAY - 1);
        held.api_key = Some("mk".into());
        keys.put_secret("account:LapseMuse", &held.to_secret(), at).unwrap();
        let mut renews = held.clone();
        renews.refresh = Some("r".into());
        renews.token_url = Some("https://auth.meta.com/oidc/device/token/".into());
        keys.put_secret("account:Renews", &renews.to_secret(), at).unwrap();
        let view = |name: &str| {
            let row: Account = serde_json::from_value(json!({ "name": name, "kind": "sign_in", "provider": "muse", "format": "responses", "address": "https://api.meta.ai", "credential": format!("account:{name}"), "state": "ok", "rev": 1, "created_rev": 1 })).unwrap();
            row.view(0)
        };
        let (muse, other) = (view("LapseMuse"), view("Renews"));
        let feed = crate::gateway::Feed::for_tests(&dir, keys, std::sync::Arc::new(crate::clock::ManualClock::at(at)), vec![muse.clone(), other.clone()]);
        assert!(!warn_of_lapse(&feed, &muse, at - DAY), "four days ahead: not yet");
        assert!(warn_of_lapse(&feed, &muse, at));
        assert!(!warn_of_lapse(&feed, &muse, at + 60_000), "once a day");
        assert!(warn_of_lapse(&feed, &muse, at + DAY), "the next day, again");
        assert!(!warn_of_lapse(&feed, &muse, at + 3 * DAY), "lapsed: said by its state instead");
        assert!(!warn_of_lapse(&feed, &other, at), "one that renews is renewed");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Only a held sign-in an added harness runs on, that is up, is renewed
    /// ahead (and said to lapse): one whose harnesses are all on pill-router
    /// or an API provider, one switched off, and one needing signing in are
    /// never touched, so none races pill-router for its refresh token and
    /// none is said to need signing in.
    #[tokio::test]
    async fn only_a_used_sign_in_that_is_up_is_renewed() {
        let dir = std::env::temp_dir().join(format!("pill-upkeep-renews-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = std::sync::Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        // No credential kept: renewing it says it needs signing in, which
        // the feed's copy shows at once.
        let view = |name: &str, state: &str, harnesses: &[&str]| {
            let row: Account = serde_json::from_value(json!({ "name": name, "kind": "sign_in", "provider": "codex", "format": "responses", "address": "https://chatgpt.com/backend-api/codex", "credential": "", "state": state, "rev": 1, "created_rev": 1 })).unwrap();
            let mut view = row.view(0);
            view.only_harnesses = true;
            view.harnesses = harnesses.iter().map(|h| (*h).to_owned()).collect();
            view
        };
        let used = view("used", "ok", &["codex"]);
        let limited = view("limited", "limited", &["codex-security"]);
        let unused = view("unused", "ok", &[]);
        let off = view("off", "off", &["codex"]);
        let mut leased = view("leased", "ok", &["codex"]);
        leased.leased = true;
        assert!(renews(&used) && renews(&limited));
        assert!(!renews(&unused) && !renews(&off) && !renews(&leased));
        assert!(!renews(&view("signing-in", "sign_in", &["codex"])));
        let clock = std::sync::Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let feed = crate::gateway::Feed::for_tests(&dir, keys, clock.clone(), vec![used, limited, unused, off, leased]);
        renew_due(&feed, &*clock).await;
        let state = |name: &str| feed.accounts_now().iter().find(|a| a.name == name).unwrap().state;
        assert_eq!(state("used"), pill_proto::AccountState::SignIn, "renewed, and found to need signing in");
        assert_eq!(state("limited"), pill_proto::AccountState::SignIn);
        assert_eq!(state("unused"), pill_proto::AccountState::Ok, "no added harness runs on it: never renewed");
        assert_eq!(state("off"), pill_proto::AccountState::Off, "switched off: never renewed");
        assert_eq!(state("leased"), pill_proto::AccountState::Ok);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lapsed_sign_in_flows_are_let_go_and_others_kept() {
        let dir = std::env::temp_dir().join(format!("pill-upkeep-flows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let flow = |account: &str, lapses_at| {
            serde_json::to_string(&crate::oauth::Flow {
                account: account.into(),
                provider: "google-antigravity".into(),
                state: "s".into(),
                verifier: "v".into(),
                redirect_uri: "http://127.0.0.1:8085/".into(),
                lapses_at,
                device_code: None,
                interval_s: None,
                sign_in_rev: None,
            })
            .unwrap()
        };
        keys.put_secret("signin:old", &flow("old", 100), 1).unwrap();
        keys.put_secret("signin:new", &flow("new", 1_000), 1).unwrap();
        keys.put_secret("signin:broken", "not a flow", 1).unwrap();
        keys.put_secret("account:kept", "a held sign-in", 1).unwrap();
        forget_lapsed_flows(&keys, 500);
        let mut left: Vec<String> = keys.secret_names().into_iter().map(|(name, _)| name).collect();
        left.sort();
        assert_eq!(left, vec!["account:kept".to_string(), "signin:new".to_string()]);
        // The prefix is the flows' alone: no member's secret or credential is named so.
        for name in ["signin:x", "SignIn:x", " signin:x", "signin:"] {
            assert!(crate::oauth::reserved(name), "{name}");
        }
        for name in ["account:x", "signin", "my-signin:x", "sign"] {
            assert!(!crate::oauth::reserved(name), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod reach_tests {
    use super::*;
    use pill_proto::{CompartmentId, ProjectId, ProjectReach, Reach, ReachCtx, ThreadReach};

    fn node(n: u8) -> Node {
        serde_json::from_value(json!({ "id": format!("nod_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "name": format!("box {n}"), "public_key": "sha256:00", "rev": 0, "created_rev": 0 })).unwrap()
    }

    fn place(n: u8, on: &Node, reach: Reach) -> Place {
        serde_json::from_value(json!({
            "id": format!("plc_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "name": format!("place {n}"), "where": "here", "at_once": 1,
            "when_full": { "then": "queue" }, "state": "on", "node": on.id, "reach": reach, "rev": 0, "created_rev": 0,
        }))
        .unwrap()
    }

    #[test]
    fn a_thread_never_sees_the_vms_a_machine_runs() {
        use pill_proto::vm::{ActiveVm, VmReport, VmState};
        let mut mac = node(1);
        let other: pill_proto::ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        mac.microvm = Some(VmReport {
            available: true,
            active: vec![ActiveVm {
                id: "vm-1".into(),
                compartment: Some("cmp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap()),
                thread: Some(other),
                label: "Sealed work".into(),
                started_at: 1,
                idle_since: None,
                state: VmState::Running,
                network: None,
            }],
            ..VmReport::default()
        });
        let member = vm_seen(&mac, true);
        assert_eq!(member.active_vms.len(), 1);
        let thread = vm_seen(&mac, false);
        assert!(thread.available && thread.active_vms.is_empty(), "{thread:?}");
        let shown = serde_json::to_string(&thread).unwrap();
        assert!(!shown.contains("vm-1") && !shown.contains("Sealed work") && !shown.contains("cmp_"), "{shown}");
    }

    /// A move of the hub is told a thread with no token, and with where it
    /// goes only where that is no machine kept from it.
    #[test]
    fn a_thread_is_told_no_token_of_a_move_nor_a_machine_kept_from_it() {
        let to = node(1);
        let mut moving = pill_proto::HubMove { to: "https://orchid.example".into(), keep_node: true, since: 1, dest: Some(pill_proto::places::MoveDest::Node { node: to.id.clone() }), old_node: Default::default(), token: Some(pill_proto::IdGen::new().id(3)) };
        let token = moving.token.clone().unwrap().to_string();
        let seen = hub_move_told(&moving, |_| true);
        assert_eq!((seen["to"].as_str(), seen["dest"]["node"].as_str()), (Some("https://orchid.example"), Some(to.id.as_str())));
        let kept = hub_move_told(&moving, |_| false);
        assert!(kept.get("to").is_none() && kept.get("dest").is_none() && kept["since"] == 1, "{kept}");
        assert!(!seen.to_string().contains(&token) && !kept.to_string().contains(&token));
        moving.dest = None;
        assert_eq!(hub_move_told(&moving, |_| false)["to"], "https://orchid.example", "a machine not in the workspace yet");
    }

    /// RC-1 P2-4: a sealed compartment's thread is told the remote
    /// commands of a machine its work reaches, never of one behind the
    /// wall (`null`); the member is told every machine's.
    #[test]
    fn a_thread_is_told_remote_commands_only_of_machines_it_reaches() {
        let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let sealed: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let (mut mine, mut theirs) = (node(1), node(2));
        mine.remote_commands = true;
        theirs.remote_commands = true;
        let named = Reach { projects: ProjectReach::Compartments { compartments: vec![sealed.clone()] }, threads: ThreadReach::None, ..Reach::nowhere() };
        let places = vec![place(1, &mine, named), place(2, &theirs, Reach::everywhere())];
        let nodes = vec![mine.clone(), theirs.clone()];
        let reaching = Reaching::work(ReachCtx { project: Some(project), compartment: Some(sealed), sealed: true, ..ReachCtx::default() });
        let reached = machines_reached(&places, &nodes, &reaching);
        assert_eq!(remote_commands_seen(&mine, Some(&reached)), json!(true));
        assert_eq!(remote_commands_seen(&theirs, Some(&reached)), Value::Null, "behind the wall: nothing told");
        assert_eq!(remote_commands_seen(&theirs, None), json!(true), "the member is told every one");
    }

    #[test]
    fn a_node_claimed_out_of_reach_is_never_shown_as_one_no_place_has() {
        let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let sealed: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let (mine, theirs, free) = (node(1), node(2), node(3));
        let named = Reach { projects: ProjectReach::Compartments { compartments: vec![sealed.clone()] }, threads: ThreadReach::None, ..Reach::nowhere() };
        let places = vec![place(1, &mine, named), place(2, &theirs, Reach::everywhere())];
        let nodes = vec![mine.clone(), theirs.clone(), free.clone()];
        // A thread of the sealed compartment sees its own place only, and
        // the node of the place it cannot see is still nobody's to it.
        let reaching = Reaching::work(ReachCtx { project: Some(project), compartment: Some(sealed), sealed: true, ..ReachCtx::default() });
        let (_, seen, claimed) = kept_to(Some(&reaching), Vec::new(), places.clone());
        assert_eq!(seen.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["place 1"]);
        assert_eq!(unclaimed(&nodes, &claimed).iter().map(|n| n.id.clone()).collect::<Vec<_>>(), std::slice::from_ref(&free.id));
        // The member sees every place, and the same free node.
        let (_, all, claimed) = kept_to(None, Vec::new(), places);
        assert_eq!(all.len(), 2);
        assert_eq!(unclaimed(&nodes, &claimed).len(), 1);
    }

    /// A thread is told a place's skills and MCP servers given to every
    /// thread or to a project it sees, naming only those; with no sight
    /// read, none given to any project. The member is told every one.
    #[test]
    fn a_thread_is_told_only_the_tools_of_projects_it_sees() {
        use crate::reads::Sight;
        let (launch, vault): (ProjectId, ProjectId) = ("prj_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "prj_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let skill = |name: &str, projects: &[&ProjectId]| -> pill_proto::NodeSkill { serde_json::from_value(json!({ "name": name, "from": format!("/skills/{name}"), "projects": projects })).unwrap() };
        let server = |name: &str, projects: &[&ProjectId]| -> pill_proto::McpServer { serde_json::from_value(json!({ "name": name, "target": format!("https://{name}.example"), "projects": projects })).unwrap() };
        let skills = vec![skill("global", &[]), skill("shared", &[&launch, &vault]), skill("vault-only", &[&vault]), skill("launch-only", &[&launch])];
        let servers = vec![server("global", &[]), server("shared", &[&launch, &vault]), server("vault-only", &[&vault]), server("launch-only", &[&launch])];
        let names = |s: &[pill_proto::NodeSkill], m: &[pill_proto::McpServer]| (s.iter().map(|x| x.name.clone()).collect::<Vec<_>>(), m.iter().map(|x| x.name.clone()).collect::<Vec<_>>());

        // The member: every one, as it is.
        let (s, m) = tools_seen(&skills, &servers, true, None);
        assert_eq!((s, m), (skills.clone(), servers.clone()));

        // A thread of `launch`: the global one, the shared one naming
        // `launch` alone, and its own.
        let row: Thread = serde_json::from_value(json!({ "id": "thr_01ARZ3NDEKTSV4RRFFQ69G5F01", "title": "A thread", "state": "warm", "origin": { "kind": "hub", "why": "a test" }, "project": launch, "rev": 0, "created_rev": 0 })).unwrap();
        let mut sight = Sight::of_member("mem_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
        sight.thread = Some(row);
        sight.projects = std::iter::once(launch.clone()).collect();
        let (s, m) = tools_seen(&skills, &servers, false, Some(&sight));
        let want = vec!["global".to_string(), "shared".into(), "launch-only".into()];
        assert_eq!(names(&s, &m), (want.clone(), want));
        assert!(s[0].projects.is_empty() && m[0].projects.is_empty());
        assert_eq!((s[1].projects.as_slice(), m[1].projects.as_slice()), (std::slice::from_ref(&launch), std::slice::from_ref(&launch)));
        let told = serde_json::to_string(&(&s, &m)).unwrap();
        assert!(!told.contains("vault") && !told.contains(vault.as_str()), "{told}");

        // A thread with no sight read: only what every thread is given,
        // never one given to a project told as every thread's.
        let (s, m) = tools_seen(&skills, &servers, false, None);
        assert_eq!(names(&s, &m), (vec!["global".to_string()], vec!["global".to_string()]));
        assert!(s[0].projects.is_empty() && m[0].projects.is_empty());
    }
}
