//! Integrations → `McpHub` (Bridge 1, `architecture/centralized-skills-and-mcp`,
//! `unify_clean`): an enabled Integration whose runtime is an MCP server is
//! one of the hub's MCP servers, through a live hub and stand-in nodes.
//!
//! - A `stdio_mcp` server's host is sent how to run it (its program, its
//!   profile, held in the OS's sandbox unless it is a machine's own) under
//!   an id worked out from the integration and its profile, and never a
//!   secret.
//! - A turn is given it by that id and its catalog name where the record's
//!   integration access lets its thread use it there: its project's grant,
//!   the machine that keeps it, or anywhere unless its owner turned that
//!   off (`proxy_allowed: false`, `#26009`); a thread of another project,
//!   or one elsewhere once the owner turns it off, is given none.
//! - A Read-only grant is never `local`: its calls go through the hub, its
//!   list filtered to read-only tools, a call of any other (or a batch)
//!   refused before it reaches the host. A call on a session the hub holds
//!   no list of is checked against one the hub asks the host for itself; a
//!   host that no longer holds the session has its caller open it again.
//! - A machine's own (`local_host_only`, as Dia) reaches no other machine on
//!   its manifest's word, only once its connection's owner opts it in.
//! - A server added by hand keeps its name while a same-named Integration
//!   is signed out.
//! - A hosted (`remote_mcp`) server is given to no turn until it is signed
//!   in, nor while its profile keeps a value its manifest no longer takes.
//!
//! The catalog is a copy of the bundled Perplexity and Better Stack
//! manifests, with two more made from Perplexity's: `ex-tools` (Read-only
//! and Standard) and `ex-local` (a machine's own, as Dia is).
//!
//! Run with `cargo test -p pill-hub --test plugins mcp_integrations_bridge::`.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::mcp::*;
use common::*;
use pill_hub::integrations::Catalog;
use pill_hub::mcp_proxy::{integration_server_id, integration_server_name, integration_tier_server_id};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, OwnerStep, OwnerStepSessionState, INTEGRATION_CUSTOM_PLUGINS_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, INTEGRATION_MCP_JSON_PROBE_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE,
};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{McpHostCatalog, McpHostSpec, McpProxyReply, McpTransport, MCP_ACCESS_DENIED};
use serde_json::{json, Value};

fn bundled() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations")
}

/// A plugins folder holding Perplexity and Better Stack as bundled, and
/// `ex-tools` and `ex-local` made from Perplexity's manifest.
fn plugins(dir: &Path) -> PathBuf {
    let root = dir.join("plugins");
    let read = |manifest: PathBuf| -> Value { serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap() };
    // Each path whole and literal: the merge train's drift guard reads them
    // here, for RUNTIME_READS (pill-merge-train.mjs).
    let perplexity = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json"));
    let better_stack = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/better-stack/pill-plugin.json"));
    let mut made = vec![("perplexity", perplexity.clone()), ("better-stack", better_stack)];
    let mut tools = perplexity.clone();
    tools["id"] = json!("dev.pill.ex-tools");
    tools["name"] = json!("Ex Tools");
    tools["runtime"]["command"] = json!("ex-tools-mcp");
    tools["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
    made.push(("ex-tools", tools));
    let mut local = perplexity;
    local["id"] = json!("dev.pill.ex-local");
    local["name"] = json!("Ex Local");
    local["runtime"]["command"] = json!("ex-local-mcp");
    local["runtime"]["execution_locality"] = json!("local_host_only");
    local["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
    // Its manifest's word is never enough for a machine's own.
    local["runtime"]["proxy_allowed"] = json!(true);
    made.push(("ex-local", local));
    for (id, manifest) in made {
        let to = root.join("integrations").join(id);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    }
    root
}

/// The servers of a catalog that are Integrations', by name.
fn bridged(catalog: &McpHostCatalog, name: &str) -> Option<McpHostSpec> {
    catalog.servers.iter().find(|spec| spec.integration.is_some() && spec.name == name).cloned()
}

#[test]
fn the_bridged_catalog_reads_whole() {
    let dir = std::env::temp_dir().join(format!("pill-bridge1-catalog-{}", std::process::id()));
    let catalog = Catalog::load(&plugins(&dir));
    assert!(catalog.skipped().is_empty(), "every manifest reads: {:?}", catalog.skipped());
    for id in ["perplexity", "better-stack", "ex-tools", "ex-local"] {
        assert!(catalog.get(id).is_some_and(pill_hub::integrations::is_mcp), "{id}");
    }
    let run = pill_hub::integrations::plan_mcp_run(catalog.get("perplexity").unwrap(), None).unwrap();
    assert!(run.proxied && run.program == "perplexity-mcp" && run.argv.is_empty(), "held in the OS's sandbox wherever its caller is: {run:?}");
    assert!(run.secret_envs.contains(&"PERPLEXITY_API_KEY".to_owned()), "its secret named, never its value");
    let local = pill_hub::integrations::plan_mcp_run(catalog.get("ex-local").unwrap(), None).unwrap();
    assert!(!local.proxied, "a machine's own runs as its own runs do");
    assert!(pill_hub::integrations::plan_mcp_run(catalog.get("better-stack").unwrap(), None).is_err(), "a hosted server runs on no machine");
    assert!(pill_hub::integrations::mcp_held_by_hub(catalog.get("ex-tools").unwrap(), pill_proto::CapabilityTier::ReadOnly));
    assert!(!pill_hub::integrations::mcp_held_by_hub(catalog.get("ex-tools").unwrap(), pill_proto::CapabilityTier::Standard));
    assert!(pill_hub::integrations::mcp_held_by_hub(catalog.get("perplexity").unwrap(), pill_proto::CapabilityTier::ReadOnly), "every Read-only grant, one that offers nothing more too");
    let local = catalog.get("ex-local").unwrap();
    assert!(local.proxy_allowed() && local.machine_local(), "on by default (#26009)");
    let _ = std::fs::remove_dir_all(dir);
}

/// The owner gives `integration` to `project`, whole, at most at `tier`.
fn grant(client: &mut Client, integration: &str, project: &str, tier: &str) {
    client.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": tier }));
}

/// The next catalog `node` is sent holding the Integration's server `name`.
async fn hosting(node: &mut StandIn, name: &str) -> McpHostSpec {
    let wanted = name.to_owned();
    let sent = catalog(node, "a catalog with the integration's server", move |c| bridged(c, &wanted).is_some()).await;
    bridged(&sent, name).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_integrations_mcp_server_is_one_of_the_hubs_held_to_its_access_and_its_level() {
    let scratch = Scratch::new("mcp-bridge1");
    let plugins = plugins(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let docs = client.created("project.create", json!({ "name": "Docs" }));
    let other = client.created("project.create", json!({ "name": "Other" }));
    let (studio_id, mut studio) = machine(&hub, "Studio", MCP_FEATURES).await;
    let (laptop_id, mut laptop) = machine(&hub, "Laptop", MCP_FEATURES).await;
    for node in [&mut studio, &mut laptop] {
        catalog(node, "an empty catalog", |c| c.servers.is_empty()).await;
    }

    // Perplexity, kept on the studio: its host is sent how to run it under
    // its worked-out id, held in the OS's sandbox, and no secret.
    let perplexity = client.created("integration.connect", json!({ "integration_id": "perplexity", "default_node": studio_id }));
    grant(&mut client, "perplexity", &docs, "read_only");
    let spec = hosting(&mut studio, "perplexity").await;
    let id = integration_server_id("perplexity", &perplexity);
    assert_eq!(spec.id, id);
    let run = spec.integration.clone().unwrap();
    assert!(run.proxied && run.program == "perplexity-mcp" && spec.secrets.is_empty(), "{spec:?}");
    assert!(matches!(&spec.transport, McpTransport::Stdio { command, .. } if command.is_empty()), "a node from before starts nothing");
    let none = tokio::time::timeout(Duration::from_secs(3), laptop.until("no catalog", |f| matches!(f, HubFrame::McpHostCatalog(c) if !c.servers.is_empty()).then_some(()))).await;
    assert!(none.is_err(), "a machine that keeps nothing is sent nothing");

    // On its own machine a Docs thread is given it (Read-only: through the
    // hub, as anywhere); elsewhere, by default (`#26009`), not once the owner
    // turns it off; another project's thread never.
    let (_, at_home) = running(&mut client, &mut studio, &studio_id, &docs).await;
    let given: Vec<_> = at_home.mcp_servers.iter().filter(|s| s.id == id).collect();
    assert_eq!(given.len(), 1, "{:?}", at_home.mcp_servers);
    assert_eq!((given[0].name.as_str(), given[0].local), ("perplexity", false), "Read-only is held by the hub on its own machine too");
    let text = serde_json::to_string(&at_home).unwrap();
    assert!(!text.contains("perplexity-mcp") && !text.contains("PERPLEXITY_API_KEY"), "no command or secret goes with a turn");
    let (_, opted) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    let given: Vec<_> = opted.mcp_servers.iter().filter(|s| s.id == id).collect();
    assert_eq!((given.len(), given.first().map(|s| s.local)), (1, Some(false)), "on by default: through the hub");
    client.done("integration.update", json!({ "connection": perplexity, "proxy_allowed": false }));
    let (_, away) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    assert!(away.mcp_servers.iter().all(|s| s.id != id), "turned off for other machines by its owner: {:?}", away.mcp_servers);
    client.done("integration.update", json!({ "connection": perplexity, "proxy_allowed": true }));
    let (_, elsewhere) = running(&mut client, &mut laptop, &laptop_id, &other).await;
    assert!(elsewhere.mcp_servers.is_empty(), "another project's thread is given none: {:?}", elsewhere.mcp_servers);

    // Ex Tools, Read-only of Read-only and Standard: never local, its list
    // held to read-only tools, any other call refused at the hub.
    let tools = client.created("integration.connect", json!({ "integration_id": "ex-tools", "default_node": studio_id }));
    client.done("integration.update", json!({ "connection": tools, "proxy_allowed": true }));
    grant(&mut client, "ex-tools", &docs, "read_only");
    hosting(&mut studio, "ex-tools").await;
    let tools_id = integration_server_id("ex-tools", &tools);
    let (_, home_turn) = running(&mut client, &mut studio, &studio_id, &docs).await;
    let held = home_turn.mcp_servers.iter().find(|s| s.id == tools_id).expect("given ex-tools");
    assert!(!held.local, "a Read-only grant of a server that offers more goes through the hub, on its own machine too");
    let (thread, turn) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    let server = tools_id.to_string();
    assert!(turn.mcp_servers.iter().any(|s| s.id == tools_id && s.name == integration_server_name("ex-tools", None, false)));

    let call = |call_id: &str, id: u64, method: &str, params: Value| request_in(call_id, &thread, &server, "session-1", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), true);
    let listed = json!({ "tools": [
        { "name": "search", "annotations": { "readOnlyHint": true }, "_meta": { "x": 1 } },
        { "name": "wipe", "annotations": { "readOnlyHint": true, "destructiveHint": true } },
        { "name": "peek" }
    ] });
    laptop.send(&call("t-1", 1, "initialize", json!({}))).await;
    let asked1 = asked(&mut studio).await;
    studio.send(&answer(&asked1)).await;
    reply(&mut laptop, "t-1").await;
    // No list held: the hub asks the host for one itself, and checks the
    // call against it; a write never reaches the host.
    laptop.send(&call("t-0", 9, "tools/call", json!({ "name": "wipe" }))).await;
    let hydrating = asked(&mut studio).await;
    assert_eq!((hydrating.message["method"].as_str(), hydrating.session_id.as_deref()), (Some("tools/list"), Some("session-1")), "the hub's own list, on the caller's session");
    studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: hydrating.call_id.clone(), session_id: hydrating.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": hydrating.message["id"], "result": listed })), error: None })).await;
    assert_eq!(code(&reply(&mut laptop, "t-0").await), MCP_ACCESS_DENIED);
    laptop.send(&call("t-2", 2, "tools/list", json!({}))).await;
    let listing = asked(&mut studio).await;
    assert_eq!(listing.message["id"], 2, "the harness's own list goes on");
    studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: listing.call_id.clone(), session_id: listing.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": 2, "result": listed })), error: None })).await;
    let got = reply(&mut laptop, "t-2").await.message.unwrap();
    let names: Vec<&str> = got["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["search"], "{got}");
    assert!(!got.to_string().contains("_meta"));
    for (n, name) in ["wipe", "peek", "nope"].into_iter().enumerate() {
        let call_id = format!("t-refused-{n}");
        laptop.send(&call(&call_id, 10 + n as u64, "tools/call", json!({ "name": name }))).await;
        assert_eq!(code(&reply(&mut laptop, &call_id).await), MCP_ACCESS_DENIED, "{name}");
    }
    laptop.send(&request_in("t-batch", &thread, &server, "session-1", json!([{ "jsonrpc": "2.0", "id": 20, "method": "tools/call", "params": { "name": "wipe" } }]), true)).await;
    assert_eq!(code(&reply(&mut laptop, "t-batch").await), -32600, "one message at a time");
    laptop.send(&call("t-3", 3, "tools/call", json!({ "name": "search", "arguments": { "query": "pill" } }))).await;
    let called = asked(&mut studio).await;
    assert_eq!(called.message["params"]["name"], "search", "the refused never reached the host");
    studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: called.call_id.clone(), session_id: called.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": 3, "result": { "content": [{ "type": "text", "text": "1 result", "_meta": { "t": "single-use" } }] } })), error: None })).await;
    let result = reply(&mut laptop, "t-3").await.message.unwrap();
    assert!(result["result"]["content"][0]["text"] == "1 result" && !result.to_string().contains("_meta"), "{result}");
    // A session neither the hub nor its host holds (idle past both): the
    // caller is told it is gone, and opens it again.
    laptop.send(&request_in("t-gone", &thread, &server, "session-2", json!({ "jsonrpc": "2.0", "id": 30, "method": "tools/call", "params": { "name": "search" } }), true)).await;
    let hydrating = asked(&mut studio).await;
    assert_eq!(hydrating.message["method"], "tools/list");
    studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: hydrating.call_id.clone(), session_id: hydrating.session_id.clone(), message: None, error: Some(pill_proto::MCP_SESSION_GONE.to_owned()) })).await;
    let gone = reply(&mut laptop, "t-gone").await;
    assert_eq!((gone.message.is_none(), gone.error.as_deref()), (true, Some(pill_proto::MCP_SESSION_GONE)), "{gone:?}");

    // A machine's own (as Dia): run unconfined on it, and given to another
    // machine's thread through the hub by default (`#26009`), whatever its
    // manifest's `proxy_allowed`, until its owner turns that off.
    let local = client.created("integration.connect", json!({ "integration_id": "ex-local", "default_node": studio_id }));
    grant(&mut client, "ex-local", &docs, "standard");
    let spec = hosting(&mut studio, "ex-local").await;
    assert!(!spec.integration.as_ref().unwrap().proxied && spec.secrets.is_empty(), "{spec:?}");
    let local_id = integration_server_id("ex-local", &local);
    let (_, opted) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    assert!(opted.mcp_servers.iter().any(|s| s.id == local_id && !s.local), "on by default, through the hub");
    let (_, at_home) = running(&mut client, &mut studio, &studio_id, &docs).await;
    assert!(at_home.mcp_servers.iter().any(|s| s.id == local_id && s.local), "Standard on its own machine: its own");
    client.done("integration.update", json!({ "connection": local, "proxy_allowed": false }));
    let (_, away) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    assert!(away.mcp_servers.iter().all(|s| s.id != local_id), "its owner turned it off: its machine's own");
    client.done("integration.update", json!({ "connection": local, "proxy_allowed": true }));

    // A hosted server not signed in is given to no one, and a server added
    // by hand of its name keeps it, its calls reaching its host.
    let added = client.done("mcp_server.add", json!({
        "name": "better-stack", "host_node": studio_id,
        "transport": { "kind": "stdio", "command": "bs-mcp" },
        "access": { "audience": { "kind": "scoped", "projects": [docs] }, "runtime": { "kind": "all" } },
    }));
    let legacy = added["output"]["row"]["id"].as_str().unwrap().to_owned();
    catalog(&mut studio, "the catalog with the server added by hand", |c| c.servers.iter().any(|s| s.id.as_str() == legacy)).await;
    client.done("integration.connect", json!({ "integration_id": "better-stack" }));
    grant(&mut client, "better-stack", &docs, "read_only");
    let (kept, later) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    let named: Vec<_> = later.mcp_servers.iter().filter(|s| s.name == "better-stack").collect();
    assert_eq!((named.len(), named.first().map(|s| s.id.as_str())), (1, Some(legacy.as_str())), "{:?}", later.mcp_servers);
    laptop.send(&request_in("l-1", &kept, &legacy, "session-9", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true)).await;
    let reached = asked(&mut studio).await;
    assert_eq!(reached.server.as_str(), legacy, "never refused as another's");
    studio.send(&answer(&reached)).await;
    assert_eq!(code(&reply(&mut laptop, "l-1").await), 0);

    // Switched off: its host stops it, and no turn is given it.
    client.done("integration.update", json!({ "connection": perplexity, "enabled": false }));
    catalog(&mut studio, "the catalog without perplexity", |c| bridged(c, "perplexity").is_none()).await;
    let (_, off) = running(&mut client, &mut studio, &studio_id, &docs).await;
    assert!(off.mcp_servers.iter().all(|s| s.id != id));
}

/// A call through the hub to an integration that bounds what Pill keeps
/// leaves with its thread's taint the tool's name and the server's, as the
/// thread was given it: what a purge finds the call by once its profile is
/// gone (`retention::server_called`). A handshake leaves neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bound_integrations_call_keeps_the_servers_name_with_its_threads_taint() {
    let scratch = Scratch::new("mcp-bridge1-retention");
    let plugins = plugins(&scratch.dir);
    let file = plugins.join("integrations/ex-tools/pill-plugin.json");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    manifest["retention"] = json!({ "purge_on_disconnect": true });
    std::fs::write(&file, manifest.to_string()).unwrap();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap()), ("PILL_HUB_DEMO_SEATS", "1")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let docs = client.created("project.create", json!({ "name": "Docs" }));
    let (studio_id, mut studio) = machine(&hub, "Studio", MCP_FEATURES).await;
    client.done("integration.connect", json!({ "integration_id": "ex-tools", "default_node": studio_id }));
    let mut profiles = Vec::new();
    for (name, slug) in [("Work", "work"), ("Home", "home")] {
        let profile = client.created("integration.profile_add", json!({ "integration_id": "ex-tools", "name": name, "slug": slug, "account_label": slug, "capability_tier": "standard" }));
        hub.signed_in(&profile);
        profiles.push(profile);
    }
    grant(&mut client, "ex-tools", &docs, "standard");
    let name = integration_server_name("ex-tools", Some("work"), true);
    hosting(&mut studio, &name).await;
    let (thread, turn) = running(&mut client, &mut studio, &studio_id, &docs).await;
    let given = turn.mcp_servers.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("given {name}: {:?}", turn.mcp_servers));
    assert!(!given.local, "bound: through the hub, on its own machine too");
    let server = given.id.to_string();
    let call = |call_id: &str, id: u64, method: &str, params: Value| request_in(call_id, &thread, &server, "session-1", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), true);
    let host = |req: &pill_proto::McpProxyReq, result: Value| NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": result })), error: None });

    let kept = |data: &Path| -> Vec<(String, String)> {
        let db = rusqlite::Connection::open_with_flags(data.join("transcripts.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut read = db.prepare("SELECT profile_id, tool_name FROM thread_retention_tool WHERE thread = ?1 AND integration_id = 'ex-tools' ORDER BY tool_name").unwrap();
        let rows = read.query_map([thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    studio.send(&call("r-1", 1, "initialize", json!({}))).await;
    let opening = asked(&mut studio).await;
    studio.send(&answer(&opening)).await;
    reply(&mut studio, "r-1").await;
    studio.send(&call("r-2", 2, "tools/list", json!({}))).await;
    let listing = asked(&mut studio).await;
    studio.send(&host(&listing, json!({ "tools": [{ "name": "search", "annotations": { "readOnlyHint": true } }] }))).await;
    reply(&mut studio, "r-2").await;
    assert!(kept(&hub.data).is_empty(), "nothing of it reached the thread yet");
    studio.send(&call("r-3", 3, "tools/call", json!({ "name": "search", "arguments": { "query": "pill" } }))).await;
    let called = asked(&mut studio).await;
    studio.send(&host(&called, json!({ "content": [{ "type": "text", "text": "1 result" }] }))).await;
    reply(&mut studio, "r-3").await;
    hub.stop();
    assert_eq!(kept(&hub.data), [(profiles[0].clone(), format!("mcp:{name}")), (profiles[0].clone(), "search".to_owned())]);
}

/// `itm_01MAJW7NGCZFEYCWD19MHVDKM3`: a machine's own server a running turn was
/// given to run in place at Standard is closed there as soon as the thread may
/// only read through the hub, or not use it at all: by its project's access
/// coming down, or by the thread moving to another project. A turn beside it
/// whose access is as it was keeps it, and the next turn has what it may.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_run_in_place_is_closed_as_a_running_turns_access_comes_down() {
    let scratch = Scratch::new("mcp-bridge1-downgrade");
    let plugins = plugins(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let [docs, kept, reads, other] = ["Docs", "Kept", "Reads", "Other"].map(|name| client.created("project.create", json!({ "name": name })));
    let (studio_id, mut studio) = machine(&hub, "Studio", MCP_FEATURES).await;
    let local = client.created("integration.connect", json!({ "integration_id": "ex-local", "default_node": studio_id }));
    grant(&mut client, "ex-local", &kept, "standard");
    grant(&mut client, "ex-local", &reads, "read_only");
    hosting(&mut studio, "ex-local").await;
    let id = integration_server_id("ex-local", &local);
    let (beside, turn) = running(&mut client, &mut studio, &studio_id, &kept).await;
    assert!(turn.mcp_servers.iter().any(|s| s.id == id && s.local), "the premise: {:?}", turn.mcp_servers);

    let access = |project: &str, tier: Option<&str>| json!({ "place": { "kind": "project", "project": project }, "integration_id": "ex-local", "all_profiles": tier.is_some(), "max_capability_tier": tier.unwrap_or("read_only") });
    // The turns of Docs given it through the hub: once Docs may not use it at
    // all it is closed for them too, in any order.
    let mut through = Vec::new();
    for (what, moved, left) in [
        ("held to Read-only", None, Some("read_only")),
        ("taken away", None, None),
        ("moved to where it may only read", Some(&reads), Some("read_only")),
        ("moved to where it may not use it", Some(&other), None),
    ] {
        grant(&mut client, "ex-local", &docs, "standard");
        let (thread, turn) = running(&mut client, &mut studio, &studio_id, &docs).await;
        assert!(turn.mcp_servers.iter().any(|s| s.id == id && s.local), "the premise: {what}: {:?}", turn.mcp_servers);
        match moved {
            Some(project) => client.done("thread.move", json!({ "thread": thread, "project": project })),
            None => client.done("integration.set_access", access(&docs, left)),
        };
        let mut due = vec![thread];
        if moved.is_none() && left.is_none() {
            due.append(&mut through);
        }
        while !due.is_empty() {
            let closed = studio.until(&format!("a close: {what}"), |f| if let HubFrame::McpProxyClose(close) = f { Some(close.clone()) } else { None }).await;
            assert_eq!((&closed.server, closed.session_id.as_deref()), (&id, None), "{what}");
            let at = due.iter().position(|thread| *thread == closed.thread).unwrap_or_else(|| panic!("{what}: {} closed, not one of {due:?}", closed.thread));
            due.remove(at);
        }

        if moved.is_none() {
            let (after, next) = running(&mut client, &mut studio, &studio_id, &docs).await;
            let given = next.mcp_servers.iter().find(|s| s.id == id).map(|s| s.local);
            assert_eq!(given, left.map(|_| false), "{what}: through the hub from then on, or not at all");
            through.extend(given.map(|_| after));
        }
    }
    // The turn beside them was never closed: each close above was another's.
    let more = tokio::time::timeout(Duration::from_secs(3), studio.until("no more closes", |f| matches!(f, HubFrame::McpProxyClose(_)).then_some(()))).await;
    assert!(more.is_err(), "{beside} keeps it, and each is closed once");
}

/// The next order of an integration `node` is sent, answered with `result`.
async fn ordered(node: &mut StandIn, result: impl FnOnce(&IntegrationOp) -> IntegrationResult) -> IntegrationOp {
    let order = node.until("an integration order", |f| if let HubFrame::Integration(order) = f { Some(order.clone()) } else { None }).await;
    let result = result(&order.op);
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })).await;
    order.op
}

/// A profile signed out, or signed in again by a step run once or live: the
/// hub ends every session it holds with the profile's servers, Read-only's
/// own and Standard's shared one, on a machine that does not end them
/// itself; a step that failed, or is still going, ends none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_signed_in_or_out_has_its_sessions_at_every_level_ended() {
    let scratch = Scratch::new("mcp-bridge1-sign-out");
    let plugins = plugins(&scratch.dir);
    let to = plugins.join("integrations/microsoft-365");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(bundled().join("microsoft-365/pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let docs = client.created("project.create", json!({ "name": "Docs" }));
    let ops = client.created("project.create", json!({ "name": "Ops" }));
    let features: Vec<&str> = MCP_FEATURES.iter().copied().chain([INTEGRATION_EXEC_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, INTEGRATION_MCP_JSON_PROBE_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE]).collect();
    let (studio_id, mut studio) = machine(&hub, "Studio", &features).await;
    let (laptop_id, mut laptop) = machine(&hub, "Laptop", MCP_FEATURES).await;
    client.created("integration.connect", json!({ "integration_id": "microsoft-365", "default_node": studio_id }));
    let work = client.created("integration.profile_add", json!({ "integration_id": "microsoft-365", "name": "Work", "slug": "work", "provider": "work", "node": studio_id, "capability_tier": "standard" }));
    grant(&mut client, "microsoft-365", &docs, "read_only");
    grant(&mut client, "microsoft-365", &ops, "standard");
    let ids = [integration_tier_server_id("microsoft-365", &work, pill_proto::CapabilityTier::ReadOnly), integration_server_id("microsoft-365", &work)];
    catalog(&mut studio, "both levels' servers", |c| ids.iter().all(|id| c.servers.iter().any(|s| s.id == *id))).await;
    let exited = |code: i32| IntegrationResult::Ran(IntegrationRunOutput { exit_code: Some(code), stdout: String::new(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: String::new(), truncated: false, duration_ms: 3, live_view_url: None });
    let command = |name: &'static str, args: Value| {
        let mut client = hub.client();
        tokio::task::spawn_blocking(move || client.done(name, args))
    };
    let step = |step: &str| json!({ "integration_id": "microsoft-365", "profile_id": "work", "step": step });
    // Its check passed (no thread may use a profile before, nor once it is
    // signed out), then a new thread's session at each level.
    let mut round = 0;
    let mut open = async |client: &mut Client, laptop: &mut StandIn, studio: &mut StandIn| {
        round += 1;
        let checking = command("integration.owner_step", step("probe"));
        ordered(studio, |_| IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
        checking.await.unwrap();
        for (project, id) in [(&docs, &ids[0]), (&ops, &ids[1])] {
            let (thread, turn) = running(client, laptop, &laptop_id, project).await;
            assert!(turn.mcp_servers.iter().any(|s| s.id == *id), "{:?}", turn.mcp_servers);
            let call = format!("o-{round}-{id}");
            laptop.send(&request_in(&call, &thread, id.as_str(), &format!("session-{round}"), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true)).await;
            let opened = tokio::select! {
                opened = asked(studio) => opened,
                refused = reply(laptop, &call) => panic!("{call}: never passed on: {refused:?}"),
            };
            assert_eq!(&opened.server, id);
            studio.send(&answer(&opened)).await;
            assert_eq!(code(&reply(laptop, &call).await), 0, "{call}");
        }
        format!("session-{round}")
    };
    // Both sessions' closes, in any order.
    let closed = async |studio: &mut StandIn, session: &str| {
        let mut left: Vec<_> = ids.to_vec();
        while !left.is_empty() {
            let at = studio.until("a close", |f| if let HubFrame::McpProxyClose(c) = f { Some(c.clone()) } else { None }).await;
            assert!(at.session_id.as_deref().is_none_or(|at| at == session), "{at:?}");
            left.retain(|id| *id != at.server);
        }
    };
    let none_closed = async |studio: &mut StandIn| {
        let none = tokio::time::timeout(Duration::from_millis(700), studio.until("no close", |f| matches!(f, HubFrame::McpProxyClose(_)).then_some(()))).await;
        assert!(none.is_err(), "no session is ended");
    };
    // A sign-out that failed ends nothing; one that ran, both.
    let session = open(&mut client, &mut laptop, &mut studio).await;
    let asking = command("integration.owner_step", step("logout"));
    ordered(&mut studio, |_| exited(1)).await;
    asking.await.unwrap();
    none_closed(&mut studio).await;
    let asking = command("integration.owner_step", step("logout"));
    let op = ordered(&mut studio, |_| exited(0)).await;
    assert!(matches!(op, IntegrationOp::OwnerStep { step: OwnerStep::Logout, .. }), "{op:?}");
    closed(&mut studio, &session).await;
    asking.await.unwrap();

    // Signed in by a step run once.
    let session = open(&mut client, &mut laptop, &mut studio).await;
    let asking = command("integration.owner_step", step("login"));
    ordered(&mut studio, |_| exited(0)).await;
    closed(&mut studio, &session).await;
    asking.await.unwrap();

    // Signed in live: nothing ended until it is done.
    let session = open(&mut client, &mut laptop, &mut studio).await;
    let starting = command("integration.owner_step_start", step("login"));
    let started = |op: &IntegrationOp| match op {
        IntegrationOp::OwnerStepStart { session_id, .. } => IntegrationResult::OwnerStepStarted { session_id: session_id.clone() },
        other => panic!("{other:?}"),
    };
    ordered(&mut studio, started).await;
    let live = starting.await.unwrap()["output"]["session_id"].as_str().unwrap().to_owned();
    for (state, exit_code) in [(OwnerStepSessionState::Running, None), (OwnerStepSessionState::Done, Some(0))] {
        let polling = command("integration.owner_step_poll", json!({ "session_id": live, "after_seq": 0, "wait_ms": 0 }));
        ordered(&mut studio, |_| IntegrationResult::OwnerStepEvents { session_id: live.clone(), state, seq: 1, chunks: Vec::new(), parsed: Default::default(), exit_code, error: None }).await;
        if state == OwnerStepSessionState::Running {
            none_closed(&mut studio).await;
        } else {
            closed(&mut studio, &session).await;
        }
        polling.await.unwrap();
    }
}

/// P2-8: a hosted MCP server's sign-in (`remote_mcp:`) is the hub's own:
/// never listed to the member or a thread, never put or dropped by name
/// over the member's socket, never asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_servers_sign_in_is_the_hubs_own_secret() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge1-reserved");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let key = pill_hub::remote_mcp::token_key("better-stack", None);
    let tokens = pill_hub::remote_mcp::RemoteMcpTokens {
        access_token: "at-synthetic-0123456789".into(),
        refresh_token: None,
        expires_at_ms: None,
        token_type: "Bearer".into(),
        granted_scope: Default::default(),
        signed_in_scopes: Vec::new(),
        issuer: String::new(),
        token_endpoint: String::new(),
        revocation_endpoint: None,
        client_id: String::new(),
        client_secret: None,
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
        resource: String::new(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        allow_resource_origin_audiences: false,
        allow_uuid_audiences: false,
        sibling_audiences: Vec::new(),
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    };
    pill_hub::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone()).save(&key, &tokens, t0).unwrap();
    assert_eq!(member.ask(json!({ "do": "secret", "name": "plain-key", "value": "a-plain-value" }))["ok"], true);

    // Never put over, nor dropped, by name.
    for asked in [json!({ "do": "secret", "name": key, "value": "planted" }), json!({ "do": "secret", "name": key.to_uppercase(), "value": "planted" }), json!({ "do": "secret", "name": key, "drop": true })] {
        let refused = member.ask(asked.clone());
        assert_eq!(refused["ok"], false, "{asked} → {refused}");
    }
    assert_eq!(pill_hub::remote_mcp::RemoteMcpTokenStore::new(hub.keys.clone()).load(&key).map(|(kept, _)| kept.access_token), Some("at-synthetic-0123456789".to_owned()), "kept as it was");

    // Never listed to the member, or to a thread.
    let listed = member.ask(json!({ "do": "secrets" }));
    assert!(listed.to_string().contains("plain-key") && !listed.to_string().contains("remote_mcp:"), "{listed}");
    member.harness("a-harness");
    member.done("account.add", json!({ "name": "Claude", "provider": "google-antigravity", "kind": "sign_in", "format": "", "address": "", "models": { "gemini-2.5-pro": "gemini-2.5-pro" } }));
    let thread = member.created("thread.create", json!({ "title": "Reads", "harness": "a-harness" }));
    let mut worker = connect_thread(&hub, &pill_proto::ThreadId::parse(&thread).unwrap(), t0);
    let read = worker.ask(json!({ "do": "read", "name": "secrets.list", "args": {} }));
    assert!(read["ok"] == true && !read.to_string().contains("remote_mcp:"), "{read}");
    assert!(pill_proto::ask::secret_name_reserved(&key), "never asked for");
}

/// A hosted profile keeping a value its manifest no longer takes, under a
/// name it still asks for (an Intercom region since gone), is given to no turn,
/// even with a sign-in kept for that very region: no address is made of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_profile_with_a_value_no_longer_offered_is_given_to_no_turn() {
    use pill_hub::mcp_proxy::{bridged_for, Reach};
    use pill_hub::remote_mcp::{token_key, RemoteMcpTokenStore, RemoteMcpTokens};
    use pill_hub::{Config, Hub, ManualClock};
    use pill_proto::{Actor, Command, EffectiveRuntime, Envelope, IntegrationProfileRow, ProfileAuthState, Thread};
    let scratch = Scratch::new("bridge1-gone-option");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = pill_hub::now_ms();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let docs = member.created("project.create", json!({ "name": "Docs" }));
    let thread = member.created("thread.create", json!({ "title": "Reads", "harness": "a-harness", "project": docs }));
    member.created("integration.connect", json!({ "integration_id": "intercom" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "intercom", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "region": "eu" } }));
    grant(&mut member, "intercom", &docs, "standard");
    signed_in(&hub, &work).await;
    let keep_for = |host: &str| {
        let tokens = RemoteMcpTokens {
            access_token: "at-synthetic-0123456789".into(),
            refresh_token: None,
            expires_at_ms: None,
            token_type: "Bearer".into(),
            granted_scope: Default::default(),
            signed_in_scopes: Vec::new(),
            issuer: String::new(),
            token_endpoint: String::new(),
            revocation_endpoint: None,
            client_id: String::new(),
            client_secret: None,
            auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
            resource: format!("https://{host}/mcp"),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
            registered_redirect: None,
            registered_scopes: Vec::new(),
            bundle_resources: Vec::new(),
            confidential: None,
        };
        RemoteMcpTokenStore::new(hub.keys.clone()).save(&token_key("intercom", Some(&work)), &tokens, t0).unwrap();
    };
    // The address of each server a turn is given, and the profile as it is.
    let given = || {
        let (bridge, thread, work) = (hub.way.mcp().expect("the hub's own MCP proxy").bridge(), thread.clone(), work.clone());
        let runtime = EffectiveRuntime::Node { node: "nod_01JD0000000000000000000073".parse().unwrap() };
        let read = hub.record.read(move |store| {
            let row = store.find::<Thread>(&thread)?.expect("the thread");
            let servers = bridged_for(store, &bridge, &row, &runtime, None, false)?;
            Ok((servers, store.find::<IntegrationProfileRow>(&work)?.expect("the profile")))
        });
        async move {
            let (servers, row) = read.await.unwrap();
            let urls: Vec<String> = servers.into_iter().map(|server| if let Reach::Remote(plan) = server.reach { plan.url } else { panic!("hosted") }).collect();
            (urls, row.auth_state)
        }
    };
    keep_for("mcp.eu.intercom.com");
    assert_eq!(given().await, (vec!["https://mcp.eu.intercom.com/mcp".to_owned()], ProfileAuthState::Ok), "the premise");

    // Straight to the record: the hub refuses this region today.
    let update: Command = serde_json::from_value(json!({ "name": "integration.profile_update", "args": { "profile": work, "fields": { "region": "ap" } } })).unwrap();
    hub.record.apply(Envelope::new("gone-option", Actor::Member { member: owner }, update)).await.unwrap();
    keep_for("mcp.ap.intercom.com");
    assert_eq!(given().await, (Vec::new(), ProfileAuthState::Ok), "still marked signed in, and given to no turn");
}

/// An MCP server of the owner's own updated in place: its host is sent how
/// to run it now, and a session the old one held is closed there, its
/// caller told it is gone so its harness opens a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_updated_plugins_mcp_server_is_started_again_from_its_new_manifest() {
    const ID: &str = "com.example.askdesk";
    const FILE: &str = "/home/sam/askdesk/pill-plugin.json";
    let scratch = Scratch::new("mcp-bridge-plugin-update");
    let plugins = plugins(&scratch.dir);
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_PLUGINS", plugins.to_str().unwrap())]);
    let mut client = hub.client();
    client.harness("a-harness");
    let docs = client.created("project.create", json!({ "name": "Docs" }));
    let features: Vec<&str> = MCP_FEATURES.iter().copied().chain([INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE]).collect();
    let (studio_id, mut studio) = machine(&hub, "Studio", &features).await;
    let (laptop_id, mut laptop) = machine(&hub, "Laptop", MCP_FEATURES).await;
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(bundled().join("perplexity").join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(ID);
    manifest["name"] = json!("Askdesk");
    manifest["tier"] = json!("custom");
    manifest["publisher"] = json!("Example");
    manifest["binary_name"] = json!("askdesk-mcp");
    manifest["runtime"]["command"] = json!("askdesk-mcp");
    manifest.as_object_mut().unwrap().remove("built_in");
    // A step its machine is asked about, answered `manifest`.
    async fn step(hub: &HubProcess, studio: &mut StandIn, name: &'static str, args: Value, manifest: &Value) -> Value {
        let mut client = hub.client();
        let asked = tokio::task::spawn_blocking(move || client.cmd(name, args));
        let id = studio.until("its file asked for", |frame| if let HubFrame::Integration(order) = frame { matches!(order.op, IntegrationOp::PluginCheck { .. }).then(|| order.id.clone()) } else { None }).await;
        let icon_svg = manifest.get("icon").map(|_| "<svg viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"6\"/></svg>".to_owned());
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id, result: IntegrationResult::PluginChecked { manifest_json: manifest.to_string(), canonical_file: FILE.into(), icon_svg } })).await;
        asked.await.unwrap().unwrap_or_else(|why| panic!("{name}: {why}"))["output"].clone()
    }
    step(&hub, &mut studio, "integration.plugin_add", json!({ "file": FILE, "node": studio_id }), &manifest).await;
    client.done("integration.plugin_approve", json!({ "plugin": ID }));
    grant(&mut client, ID, &docs, "read_only");
    let of = |spec: &McpHostSpec| spec.integration.as_ref().is_some_and(|run| run.program == "askdesk-mcp");
    let sent = catalog(&mut studio, "the plugin's server", |c| c.servers.iter().any(of)).await;
    let was = sent.servers.into_iter().find(|spec| of(spec)).unwrap();
    assert!(was.integration.as_ref().unwrap().fixed_args.is_empty(), "{was:?}");

    // A session of it, opened from the laptop.
    let (thread, turn) = running(&mut client, &mut laptop, &laptop_id, &docs).await;
    assert!(turn.mcp_servers.iter().any(|server| server.id == was.id), "{:?}", turn.mcp_servers);
    let server = was.id.to_string();
    laptop.send(&request_in("u-1", &thread, &server, "session-1", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true)).await;
    let opened = asked(&mut studio).await;
    studio.send(&answer(&opened)).await;
    reply(&mut laptop, "u-1").await;

    manifest["runtime"]["args"] = json!(["--quiet"]);
    let hash = pill_hub::custom_plugins::sha256_of(&manifest.to_string());
    let updated = step(&hub, &mut studio, "integration.plugin_update", json!({ "plugin": ID, "manifest_sha256": hash }), &manifest).await;
    assert_eq!((updated["kind"].as_str(), updated["changes"].clone()), (Some("integration_plugin_updated"), json!([{ "what": "program", "added": ["askdesk-mcp --quiet"], "removed": ["askdesk-mcp"] }])));
    let (mut closed, mut now) = (false, None);
    studio
        .until("the old session closed and the new server sent", |frame| {
            match frame {
                HubFrame::McpProxyClose(close) if close.thread == thread && close.server == was.id => closed = true,
                HubFrame::McpHostCatalog(sent) => now = sent.servers.iter().find(|spec| of(spec) && spec.integration.as_ref().is_some_and(|run| run.fixed_args == ["--quiet"])).cloned().or(now.take()),
                _ => {}
            }
            (closed && now.is_some()).then_some(())
        })
        .await;
    assert_eq!(now.map(|spec| spec.id), Some(was.id), "the same server to its threads");
}
