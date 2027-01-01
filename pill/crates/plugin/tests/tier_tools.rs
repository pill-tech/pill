//! Per-level MCP tool allowlists (`runtime.tier_tools`,
//! `itm_01MA2YQFA853SXYMMP923CNXM2`): only on one MCP server (`remote_mcp`
//! or `stdio_mcp`, never a cli or a bundle) that names its levels, each
//! level listed offered, non-empty, bounded, unique and made of tool names,
//! a lower level never naming a tool a higher one does not, the Read-only
//! tools said in one place, every probe and trigger a Read-only read; and
//! what a level is held to ([`TierTools::ceiling`]).

use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest, TierTools, TIER_TOOLS_MOST};
use serde_json::{json, Value};

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json"),
        "grafana" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/grafana/pill-plugin.json"),
        "notion" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/notion/pill-plugin.json"),
        "perplexity" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/perplexity/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn shipped(folder: &str) -> Value {
    let path = manifest_of(folder);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A key-signed hosted server, Read-only held by annotations, its key
/// proved with `get_thing`.
fn remote() -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.hosted",
        "name": "Hosted",
        "version": "0.1.0",
        "kind": "integration",
        "publisher": "Your name",
        "icon": "icon.svg",
        "summary": "A hosted server",
        "category": "software_cloud",
        "tier": "official_remote_mcp",
        "license": "LicenseRef-Proprietary-Remote-MCP",
        "runtime": {
            "mode": "remote_mcp",
            "remote_mcp_url": "https://mcp.example.com/mcp",
            "os_support": ["macos", "linux", "windows"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only", "standard", "admin"]
        },
        "profiles": { "multi_profile": true, "isolation": "keychain_namespace" },
        "auth": {
            "flow": "api_key_guided",
            "secrets": [{ "name": "token", "env": "HOSTED_TOKEN", "label": "Token" }],
            "test_mcp_tool": { "name": "get_thing", "arguments": {} }
        },
        "agent_hints": { "summary_line": "Hosted: read and write things.", "safety_notes": ["Closed-source hosted server."] },
        "permissions": { "network": ["mcp.example.com"] }
    })
}

/// [`remote`] signed in with OAuth instead: no probe.
fn oauth() -> Value {
    let mut manifest = remote();
    manifest["profiles"]["isolation"] = json!("oauth_token_set");
    manifest["auth"] = json!({ "flow": "remote_mcp_oauth" });
    manifest
}

/// Perplexity's stdio server, offering Read-only and Standard.
fn stdio() -> Value {
    let mut manifest = shipped("perplexity");
    manifest["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
    manifest
}

fn levels(value: Value) -> impl Fn(&mut Value) {
    move |manifest: &mut Value| manifest["runtime"]["tier_tools"] = value.clone()
}

fn with(base: Value, change: impl Fn(&mut Value)) -> Value {
    let mut manifest = base;
    change(&mut manifest);
    manifest
}

fn parse(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("reads")
}

fn passes(value: Value) -> IntegrationManifest {
    let manifest = parse(value);
    assert_eq!(manifest.check(None, true), Ok(()));
    manifest
}

fn refused(value: Value, words: &str) {
    let wrong = parse(value).check(None, true).expect_err("refused");
    assert!(wrong.iter().any(|w| w.contains(words)), "expected {words:?} in {wrong:#?}");
}

fn names(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn the_bases_pass_with_and_without_tier_tools() {
    for base in [remote(), oauth(), stdio()] {
        passes(base.clone());
    }
    passes(with(remote(), levels(json!({ "read_only": ["get_thing"], "standard": ["get_thing", "put_thing"] }))));
    passes(with(oauth(), levels(json!({ "standard": ["get_thing", "put_thing"] }))));
    passes(with(oauth(), levels(json!({ "admin": ["get_thing", "put_thing", "drop_thing"] }))));
    passes(with(stdio(), levels(json!({ "read_only": ["perplexity_search"], "standard": ["perplexity_search", "perplexity_ask"] }))));
    passes(with(stdio(), levels(json!({ "standard": ["perplexity_search", "perplexity_ask"] }))));
}

#[test]
fn tier_tools_round_trip_and_refuse_an_unknown_level() {
    let manifest = passes(with(remote(), levels(json!({ "read_only": ["get_thing"], "admin": ["get_thing", "drop_thing"] }))));
    let held = manifest.runtime.tier_tools.clone().expect("read");
    assert_eq!(held, TierTools { read_only: Some(names(&["get_thing"])), standard: None, admin: Some(names(&["get_thing", "drop_thing"])) });
    let again = IntegrationManifest::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again.runtime.tier_tools, Some(held));
    assert!(IntegrationManifest::from_value(with(remote(), levels(json!({ "owner": ["x"] })))).is_err(), "an unknown level is not read");
}

#[test]
fn only_one_mcp_server_takes_tier_tools() {
    let mut cli = shipped("perplexity");
    cli["runtime"]["mode"] = json!("cli");
    cli["auth"].as_object_mut().unwrap().remove("test_mcp_tool");
    cli["auth"]["test_args"] = json!(["--version"]);
    cli["runtime"]["tier_tools"] = json!({ "read_only": ["perplexity_search"] });
    refused(cli, "runtime.tier_tools is for an MCP server");

    let mut bundle = shipped("google-workspace");
    passes(bundle.clone());
    bundle["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
    bundle["runtime"]["tier_tools"] = json!({ "standard": ["search_threads"] });
    refused(bundle, "a bundle's servers (runtime.remote_mcp_servers) may name the same tool");
}

#[test]
fn every_level_listed_is_offered_and_sound() {
    refused(with(remote(), |m| {
        m["runtime"].as_object_mut().unwrap().remove("capability_tiers");
        m["runtime"]["tier_tools"] = json!({ "standard": ["get_thing"] });
    }), "runtime.tier_tools needs runtime.capability_tiers");
    refused(with(remote(), levels(json!({}))), "runtime.tier_tools lists no level");
    refused(with(stdio(), levels(json!({ "admin": ["perplexity_search"] }))), "runtime.tier_tools.admin: runtime.capability_tiers does not offer that level");
    refused(with(remote(), levels(json!({ "standard": [] }))), "runtime.tier_tools.standard lists no tool");
    refused(with(remote(), levels(json!({ "standard": ["get_thing", "get_thing"] }))), "runtime.tier_tools.standard lists an entry twice");
    for bad in ["", "get thing", "get/thing", "ünïcode", &"x".repeat(129)] {
        refused(with(remote(), levels(json!({ "standard": ["get_thing", bad] }))), "is not a tool's name");
    }
    passes(with(remote(), levels(json!({ "standard": ["get_thing", "a.b-c_D9", "x".repeat(128)] }))));
    let most: Vec<String> = std::iter::once("get_thing".to_owned()).chain((1..TIER_TOOLS_MOST).map(|n| format!("tool_{n}"))).collect();
    passes(with(remote(), levels(json!({ "standard": most }))));
    let over: Vec<String> = most.iter().cloned().chain(std::iter::once("one_more".to_owned())).collect();
    refused(with(remote(), levels(json!({ "standard": over }))), &format!("names more than {TIER_TOOLS_MOST} tools"));
}

#[test]
fn a_lower_level_never_names_a_tool_a_higher_one_does_not() {
    refused(with(remote(), levels(json!({ "read_only": ["get_thing", "list_things"], "standard": ["get_thing"] }))), "runtime.tier_tools.read_only names list_things, which runtime.tier_tools.standard does not");
    refused(with(remote(), levels(json!({ "read_only": ["get_thing"], "admin": ["drop_thing"] }))), "runtime.tier_tools.read_only names get_thing, which runtime.tier_tools.admin does not");
    refused(with(remote(), levels(json!({ "standard": ["get_thing", "put_thing"], "admin": ["get_thing"] }))), "runtime.tier_tools.standard names put_thing, which runtime.tier_tools.admin does not");
    passes(with(remote(), levels(json!({ "read_only": ["get_thing"], "standard": ["get_thing", "put_thing"], "admin": ["get_thing", "put_thing", "drop_thing"] }))));
}

#[test]
fn read_only_tools_are_said_in_one_place() {
    let allowlist = |m: &mut Value| m["auth"]["remote_mcp_api_key"] = json!({ "read_only_enforcement": "tool_allowlist", "read_only_tools": ["get_thing", "list_things"] });
    passes(with(remote(), allowlist));
    refused(
        with(remote(), |m| {
            allowlist(m);
            m["runtime"]["tier_tools"] = json!({ "read_only": ["get_thing"], "standard": ["get_thing", "list_things"] });
        }),
        "declare Read-only tools in one place",
    );
    // Beside a key's own allowlist, a higher level names every one of it.
    passes(with(remote(), |m| {
        allowlist(m);
        m["runtime"]["tier_tools"] = json!({ "standard": ["get_thing", "list_things", "put_thing"] });
    }));
    refused(
        with(remote(), |m| {
            allowlist(m);
            m["runtime"]["tier_tools"] = json!({ "standard": ["get_thing", "put_thing"] });
        }),
        "auth.remote_mcp_api_key.read_only_tools names list_things, which runtime.tier_tools.standard does not",
    );
    refused(
        with(remote(), |m| {
            allowlist(m);
            m["runtime"]["tier_tools"] = json!({ "admin": ["get_thing"] });
        }),
        "auth.remote_mcp_api_key.read_only_tools names list_things, which runtime.tier_tools.admin does not",
    );
}

#[test]
fn every_probe_is_a_read_a_read_only_grant_may_call() {
    passes(with(remote(), levels(json!({ "read_only": ["get_thing"] }))));
    refused(with(remote(), levels(json!({ "read_only": ["list_things"], "standard": ["list_things", "get_thing"] }))), "auth.test_mcp_tool get_thing is not among the tools runtime.tier_tools lets a Read-only grant call");
    // No Read-only list: the next level up holds the probe.
    refused(with(remote(), levels(json!({ "standard": ["put_thing"] }))), "auth.test_mcp_tool get_thing is not among");
    passes(with(remote(), levels(json!({ "standard": ["get_thing", "put_thing"] }))));
    refused(with(stdio(), levels(json!({ "read_only": ["perplexity_ask"], "standard": ["perplexity_ask"] }))), "auth.test_mcp_tool perplexity_search is not among");
}

/// A `stdio_mcp` server's trigger is polled by its own machine, which is
/// told no list, so a tool off the Read-only ceiling is refused here.
#[test]
fn every_trigger_calls_a_tool_a_read_only_grant_may_call() {
    for (folder, tool, id) in [("notion", "notion-fetch", "page.changed"), ("grafana", "alerting_rules_read", "alerts.state_changed")] {
        let base = shipped(folder);
        let tools: Vec<String> = base["triggers"].as_array().unwrap().iter().filter_map(|t| t["tool_name"].as_str().map(str::to_owned)).collect();
        let probe = base["auth"]["test_mcp_tool"]["name"].as_str().map(str::to_owned);
        let reads: Vec<String> = tools.iter().cloned().chain(probe).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let without: Vec<String> = reads.iter().filter(|name| *name != tool).cloned().chain(std::iter::once("other_read".to_owned())).collect();
        let over: Vec<String> = without.iter().cloned().chain(std::iter::once(tool.to_owned())).collect();
        passes(with(base.clone(), levels(json!({ "read_only": reads }))));
        passes(with(base.clone(), levels(json!({ "standard": reads }))));
        let words = format!("trigger {id}: tool_name {tool} is not among the tools runtime.tier_tools lets a Read-only grant call");
        refused(with(base.clone(), levels(json!({ "read_only": without }))), &words);
        // Named at Standard, yet not at Read-only; and off the one list there is.
        refused(with(base.clone(), levels(json!({ "read_only": without, "standard": over }))), &words);
        refused(with(base, levels(json!({ "standard": without }))), &words);
    }
}

/// A trigger's tool the Read-only list names is called of a server that
/// annotates none of its tools, as one a key's `read_only_tools` names is:
/// never over the server's own word that it writes. A higher level's list
/// is no list of reads, and no list lets a write's name by.
#[test]
fn a_trigger_reads_by_the_read_only_list_where_its_server_says_nothing() {
    use pill_proto::integrations_exec::check_polled_tool;
    for (folder, tool, id) in [("notion", "notion-fetch", "page.changed"), ("grafana", "alerting_rules_read", "alerts.state_changed")] {
        let base = shipped(folder);
        let probe = base["auth"]["test_mcp_tool"]["name"].as_str().map(str::to_owned);
        let reads: std::collections::BTreeSet<String> = base["triggers"].as_array().unwrap().iter().filter_map(|t| t["tool_name"].as_str().map(str::to_owned)).chain(probe).collect();
        for (lists, named) in [(json!({ "read_only": reads }), true), (json!({ "read_only": reads, "standard": reads }), true), (json!({ "standard": reads }), false)] {
            let mut manifest = passes(with(base.clone(), levels(lists.clone())));
            let trigger = manifest.triggers.iter_mut().find(|trigger| trigger.id == id).unwrap();
            // What it is narrowed by is not what is asked here.
            trigger.params.clear();
            trigger.tool_args.clear();
            let trigger = trigger.clone();
            let call = manifest.trigger_tool(&trigger, &Default::default(), None, pill_proto::CapabilityTier::ReadOnly).unwrap().unwrap();
            assert_eq!(call.named_read_only, named, "{folder} {lists}");
            let polls = |annotations: Value| check_polled_tool(&call, &[json!({ "name": tool, "annotations": annotations })]).is_ok();
            assert_eq!(polls(json!({})), named, "{folder} {lists}");
            assert!(polls(json!({ "readOnlyHint": true })), "{folder} {lists}");
            for writes in [json!({ "readOnlyHint": false }), json!({ "destructiveHint": true }), json!({ "readOnlyHint": true, "destructiveHint": true })] {
                assert!(!polls(writes.clone()), "{folder} {lists} {writes}");
            }
        }
    }
    let mut writes = shipped("notion");
    let was = writes["triggers"][0]["tool_name"].as_str().unwrap().to_owned();
    writes["triggers"][0]["tool_name"] = json!("notion-create-pages");
    refused(with(writes, levels(json!({ "read_only": [was, "notion-fetch", "notion-search", "notion-create-pages"] }))), "tool_name notion-create-pages reads as one that changes something");
}

#[test]
fn a_keys_read_only_tools_fall_back_to_tier_tools() {
    let manifest = passes(with(remote(), levels(json!({ "read_only": ["get_thing"], "standard": ["get_thing", "put_thing"] }))));
    assert_eq!(manifest.remote_mcp_api_key(None).unwrap().read_only_tools, Some(names(&["get_thing"])));
    let plain = passes(remote());
    assert_eq!(plain.remote_mcp_api_key(None).unwrap().read_only_tools, None, "annotations hold it");
    let standard_only = passes(with(remote(), levels(json!({ "standard": ["get_thing", "put_thing"] }))));
    assert_eq!(standard_only.remote_mcp_api_key(None).unwrap().read_only_tools, None, "a ceiling alone is no list of reads");
    let own = passes(with(remote(), |m| m["auth"]["remote_mcp_api_key"] = json!({ "read_only_enforcement": "tool_allowlist", "read_only_tools": ["get_thing"] })));
    assert_eq!(own.remote_mcp_api_key(None).unwrap().read_only_tools, Some(names(&["get_thing"])));
}

#[test]
fn a_level_is_held_by_its_own_list_else_the_next_one_up() {
    let all = TierTools { read_only: Some(names(&["r"])), standard: Some(names(&["r", "w"])), admin: Some(names(&["r", "w", "d"])) };
    assert_eq!(all.given(CapabilityTier::Standard), Some(names(&["r", "w"]).as_slice()));
    assert_eq!(all.ceiling(CapabilityTier::ReadOnly), Some(names(&["r"]).as_slice()));
    assert_eq!(all.ceiling(CapabilityTier::Admin), Some(names(&["r", "w", "d"]).as_slice()));

    let standard = TierTools { standard: Some(names(&["r", "w"])), ..TierTools::default() };
    assert_eq!(standard.given(CapabilityTier::ReadOnly), None);
    assert_eq!(standard.ceiling(CapabilityTier::ReadOnly), Some(names(&["r", "w"]).as_slice()), "Read-only never reaches past Standard");
    assert_eq!(standard.ceiling(CapabilityTier::Standard), Some(names(&["r", "w"]).as_slice()));
    assert_eq!(standard.ceiling(CapabilityTier::Admin), None, "nothing listed at or above Admin");

    let read_only = TierTools { read_only: Some(names(&["r"])), ..TierTools::default() };
    assert_eq!(read_only.ceiling(CapabilityTier::ReadOnly), Some(names(&["r"]).as_slice()));
    assert_eq!(read_only.ceiling(CapabilityTier::Standard), None, "a lower list never holds a higher level");

    let admin = TierTools { admin: Some(names(&["r", "w", "d"])), ..TierTools::default() };
    for tier in CapabilityTier::ALL {
        assert_eq!(admin.ceiling(tier), Some(names(&["r", "w", "d"]).as_slice()), "{tier:?}");
    }
    assert_eq!(TierTools::default().ceiling(CapabilityTier::ReadOnly), None);
}
