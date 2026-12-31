//! The product analytics, roadmap, customer feedback and feature-flag
//! built-ins: each a vendor's own hosted MCP server, reached at the address
//! its live RFC 9728 metadata names as `resource` (each AUDIT.md), offering
//! Read-only first and holding it as its AUDIT.md says.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest, ReadOnlyEnforcement, RemoteMcpClientRegistration};

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "amplitude" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/amplitude/pill-plugin.json"),
        "canny" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/canny/pill-plugin.json"),
        "growthbook" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/growthbook/pill-plugin.json"),
        "launchdarkly" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/launchdarkly/pill-plugin.json"),
        "mixpanel" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/mixpanel/pill-plugin.json"),
        "pendo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pendo/pill-plugin.json"),
        "productboard" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/productboard/pill-plugin.json"),
        "statsig" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/statsig/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn shipped(folder: &str) -> IntegrationManifest {
    let path = manifest_of(folder);
    IntegrationManifest::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

/// Where the server's scopes split reading from writing, Read-only asks for
/// the read scopes alone and is held by scopes and annotations both; where
/// they don't, by annotations. Every one signs in by dynamic registration
/// and keeps no key.
#[test]
fn product_and_flag_servers_reach_their_live_addresses_and_hold_read_only() {
    let both = [
        ("amplitude", vec!["all:read", "offline_access"], vec!["all:read", "all:write", "offline_access"], "all:write"),
        ("statsig", vec!["personal_read_only"], vec!["personal_read_write"], "personal_read_write"),
        ("launchdarkly", vec!["reader", "offline_access"], vec!["reader", "writer", "observability", "offline_access"], "writer"),
    ];
    for (folder, read_only, standard, write) in both {
        let manifest = shipped(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{folder}");
        let spec = manifest.auth.remote_mcp_oauth.as_ref().unwrap();
        assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::Both, "{folder}: scopes and annotations");
        let asked = manifest.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
        assert_eq!(asked, read_only, "{folder}");
        assert!(!asked.iter().any(|s| s == write), "{folder}: Read-only never asks for {write}");
        assert_eq!(manifest.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap(), standard, "{folder}");
        assert!(manifest.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "{folder}: no admin level");
    }
    for folder in ["mixpanel", "productboard", "canny", "growthbook", "pendo"] {
        let manifest = shipped(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{folder}");
        let spec = manifest.auth.remote_mcp_oauth.as_ref().unwrap();
        assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::ToolAnnotations, "{folder}: its scopes can't narrow a grant");
        assert_eq!(manifest.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap(), Vec::<String>::new(), "{folder}: the server's own scopes");
    }
    for folder in ["amplitude", "mixpanel", "productboard", "canny", "growthbook", "statsig", "launchdarkly", "pendo"] {
        let manifest = shipped(folder);
        assert!(manifest.auth.secrets.is_empty(), "{folder}: no key is ever kept");
        let client = manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
        assert_eq!((client.registration, client.redirect_uri.as_str()), (RemoteMcpClientRegistration::Auto, "http://127.0.0.1:51122/"), "{folder}: dynamic registration, loopback redirect");
    }

    // One server each.
    for (folder, url) in [
        ("productboard", "https://mcp.productboard.com"),
        ("canny", "https://api.canny.io/api/mcp/v1"),
        ("growthbook", "https://mcp.growthbook.io/mcp"),
        ("statsig", "https://api.statsig.com/v3/mcp"),
        ("launchdarkly", "https://mcp.launchdarkly.com/mcp"),
    ] {
        assert_eq!(shipped(folder).remote_mcp_url(None, &BTreeMap::new()).unwrap(), url, "{folder}");
    }
    // A server per region, filled from the select's own options alone.
    for (folder, regions) in [
        ("amplitude", vec![("us", "https://mcp.amplitude.com/mcp"), ("eu", "https://mcp.eu.amplitude.com/mcp")]),
        ("mixpanel", vec![("us", "https://mcp.mixpanel.com/mcp"), ("eu", "https://mcp-eu.mixpanel.com/mcp"), ("in", "https://mcp-in.mixpanel.com/mcp")]),
        (
            "pendo",
            vec![
                ("us", "https://app.pendo.io/mcp/v0/shttp"),
                ("us1", "https://us1.app.pendo.io/mcp/v0/shttp"),
                ("eu", "https://app.eu.pendo.io/mcp/v0/shttp"),
                ("jpn", "https://app.jpn.pendo.io/mcp/v0/shttp"),
                ("au", "https://app.au.pendo.io/mcp/v0/shttp"),
            ],
        ),
    ] {
        let manifest = shipped(folder);
        assert_eq!(manifest.auth.fields[0].options.len(), regions.len(), "{folder}");
        assert_eq!(manifest.remote_mcp_url(None, &BTreeMap::new()).unwrap(), regions[0].1, "{folder}: US by default");
        for (region, url) in &regions {
            assert_eq!(manifest.remote_mcp_url(None, &fields(&[("region", region)])).unwrap(), *url, "{folder} {region}");
            let host = url.trim_start_matches("https://").split('/').next().unwrap();
            assert!(manifest.permissions.network.iter().any(|h| h == host), "{folder}: {host} in permissions.network");
        }
        assert!(manifest.remote_mcp_url(None, &fields(&[("region", "evil.example.com")])).is_err(), "{folder}");
    }
}
