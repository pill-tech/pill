//! Hosted MCP servers: a `remote_mcp_url` filled only from a select's own
//! options (Zoho's data centers) or with one company's subdomain of a
//! pinned domain (BambooHR), `auth.remote_mcp_oauth` (CIMD, the
//! member's own client, scopes per level and what holds a Read-only
//! grant), and the shipped manifests that use them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{
    check_cimd_url, check_remote_mcp_redirect_uri, CapabilityTier, IntegrationManifest, OauthScopes, ReadOnlyEnforcement, RemoteMcpClientRegistration, RemoteMcpOauthSpec, SiblingAudience, TokenEndpointAuthMethod,
};
use serde_json::{json, Value};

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
        "category": "files_documents",
        "tier": "official_remote_mcp",
        "license": "LicenseRef-Proprietary-Remote-MCP",
        "runtime": {
            "mode": "remote_mcp",
            "remote_mcp_url": "https://mcp.example.com/mcp",
            "os_support": ["macos", "linux", "windows"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": true, "isolation": "oauth_token_set" },
        "auth": { "flow": "remote_mcp_oauth" },
        "agent_hints": { "summary_line": "Hosted: read and write things.", "safety_notes": ["Closed-source hosted server."] },
        "permissions": { "network": ["mcp.example.com"] }
    })
}

fn regional() -> Value {
    let mut manifest = remote();
    manifest["runtime"]["remote_mcp_url"] = json!("https://books.zohomcp.{region.tld}/mcp/message");
    manifest["auth"]["fields"] = json!([{
        "name": "region",
        "label": "Data center",
        "type": "select",
        "default": "us",
        "options": [
            { "value": "us", "label": "United States", "vars": { "tld": "com" } },
            { "value": "eu", "label": "Europe", "vars": { "tld": "eu" } },
            { "value": "au", "label": "Australia", "vars": { "tld": "com.au" } }
        ]
    }]);
    manifest
}

fn parse(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("reads")
}

fn passes(value: Value) {
    let manifest = parse(value);
    assert_eq!(manifest.check(None, true), Ok(()));
}

fn refused(value: Value, words: &str) {
    let wrong = parse(value).check(None, true).expect_err("refused");
    assert!(wrong.iter().any(|w| w.contains(words)), "expected {words:?} in {wrong:#?}");
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn with_oauth(spec: Value) -> Value {
    let mut manifest = remote();
    manifest["auth"]["remote_mcp_oauth"] = spec;
    manifest
}

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "asana" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/asana/pill-plugin.json"),
        "attio" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/attio/pill-plugin.json"),
        "bamboohr" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/bamboohr/pill-plugin.json"),
        "box" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/box/pill-plugin.json"),
        "calendly" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/calendly/pill-plugin.json"),
        "canva" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/canva/pill-plugin.json"),
        "confluence" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/confluence/pill-plugin.json"),
        "courtlistener" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/courtlistener/pill-plugin.json"),
        "front" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/front/pill-plugin.json"),
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json"),
        "gusto" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gusto/pill-plugin.json"),
        "hubspot" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/hubspot/pill-plugin.json"),
        "jira" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/jira/pill-plugin.json"),
        "miro" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/miro/pill-plugin.json"),
        "pagerduty" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pagerduty/pill-plugin.json"),
        "pandadoc" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pandadoc/pill-plugin.json"),
        "personio" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/personio/pill-plugin.json"),
        "rippling" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/rippling/pill-plugin.json"),
        "run-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/run-cloud/pill-plugin.json"),
        "slack" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/slack/pill-plugin.json"),
        "splunk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/splunk/pill-plugin.json"),
        "xero" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/xero/pill-plugin.json"),
        "zoho-books" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-books/pill-plugin.json"),
        "zoho-crm" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-crm/pill-plugin.json"),
        "zoho-desk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-desk/pill-plugin.json"),
        "zoho-mail" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-mail/pill-plugin.json"),
        "zoho-projects" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-projects/pill-plugin.json"),
        "zoho-workdrive" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-workdrive/pill-plugin.json"),
        "zoom" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoom/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn shipped(folder: &str) -> IntegrationManifest {
    let path = manifest_of(folder);
    IntegrationManifest::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

// ------------------------------------------------------ one's subdomain

const LABEL: &str = "^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$";

/// A vendor that gives each company its own subdomain.
fn tenant() -> Value {
    let mut manifest = remote();
    manifest["runtime"]["remote_mcp_url"] = json!("https://{subdomain}.example.com/api/mcp");
    manifest["auth"]["fields"] = json!([{ "name": "subdomain", "label": "Company subdomain", "pattern": LABEL }]);
    manifest["permissions"]["network"] = json!(["*.example.com"]);
    manifest
}

/// What is no single DNS label, or one another name hides in.
fn not_labels() -> Vec<String> {
    let mut all: Vec<String> = [
        "", " ", "a.b", "acme.", ".acme", ".", "..", "acme@evil.com", "acme:x@evil", "evil.com/", "evil.com#", "evil.com?", "acme:8443", "acme/x", "acme\\x", "acme?x", "acme#x", "acme%2eevil", "acme%00", "-acme", "acme-", "-", "ACME", "Acme",
        "acme_x", "ac me", " acme", "acme ", "acme\n", "acme\r\nX-Evil: 1", "acme\t", "acm\u{e9}", "\u{430}cme", "acme\u{3002}evil", "acme\u{ff0e}evil", "acme\u{200b}", "xn--acme-9qa", "ab--cd", "{subdomain}", "[::1]", "*",
    ]
    .iter()
    .map(|value| (*value).to_owned())
    .collect();
    all.push("a".repeat(64));
    all
}

#[test]
fn a_company_subdomain_fills_one_label_before_the_pinned_domain() {
    passes(tenant());
    let manifest = parse(tenant());
    let url = |value: &str| manifest.remote_mcp_url(None, &fields(&[("subdomain", value)]));
    for label in ["acme", "a", "7", "123", "acme-hr-2", &"a".repeat(63)] {
        assert_eq!(url(label).unwrap(), format!("https://{label}.example.com/api/mcp"));
    }
    assert!(manifest.remote_mcp_url(None, &BTreeMap::new()).unwrap_err().contains("no value"), "none given");
    for bad in not_labels() {
        let why = url(&bad).expect_err(&format!("{bad:?} is refused"));
        assert!(bad.trim().len() < 4 || !why.contains(&bad), "{bad:?} is not said back: {why}");
    }
    // No path, and a domain of more names.
    let mut bare = tenant();
    bare["runtime"]["remote_mcp_url"] = json!("https://{subdomain}.mcp.example.co.uk");
    bare["permissions"]["network"] = json!(["*.mcp.example.co.uk"]);
    passes(bare.clone());
    assert_eq!(parse(bare).remote_mcp_url(None, &fields(&[("subdomain", "acme")])).unwrap(), "https://acme.mcp.example.co.uk");
    // Signed in to with a key, or with nothing: the same rule.
    let mut open = tenant();
    open["auth"]["flow"] = json!("none");
    passes(open);
}

/// The value is held when the address is made, whatever the manifest's
/// pattern lets by: a manifest that was never checked still reaches no
/// other host, and a default or a choice's `set` is held as a typed one.
#[test]
fn a_company_subdomain_is_held_again_when_the_address_is_made() {
    for pattern in [None, Some(".*"), Some("(?s).*")] {
        let mut loose = tenant();
        match pattern {
            Some(pattern) => loose["auth"]["fields"][0]["pattern"] = json!(pattern),
            None => drop(loose["auth"]["fields"][0].as_object_mut().unwrap().remove("pattern")),
        }
        refused(loose.clone(), "one DNS label alone");
        let manifest = parse(loose);
        for bad in not_labels() {
            assert!(manifest.remote_mcp_url(None, &fields(&[("subdomain", &bad)])).is_err(), "{pattern:?} lets {bad:?} by");
        }
        assert_eq!(manifest.remote_mcp_url(None, &fields(&[("subdomain", "acme")])).unwrap(), "https://acme.example.com/api/mcp");
    }
    let mut defaulted = tenant();
    defaulted["auth"]["fields"][0]["default"] = json!("evil.com/");
    refused(defaulted.clone(), "whose default");
    assert!(parse(defaulted).remote_mcp_url(None, &BTreeMap::new()).is_err());
    let mut set = tenant();
    set["auth"]["fields"] = json!([
        { "name": "subdomain", "label": "Company subdomain", "pattern": LABEL },
        { "name": "plan", "label": "Plan", "type": "select", "default": "one", "options": [{ "value": "one", "label": "One", "set": { "subdomain": "evil.com/" } }] }
    ]);
    assert!(parse(set).remote_mcp_url(None, &BTreeMap::new()).unwrap_err().contains("one name before .example.com"));
    // A manifest that names no such wildcard fills nothing either.
    let mut unnamed = tenant();
    unnamed["permissions"]["network"] = json!(["api.example.com"]);
    assert!(parse(unnamed).remote_mcp_url(None, &fields(&[("subdomain", "acme")])).is_err());
}

#[test]
fn a_company_subdomain_goes_nowhere_else_in_an_address() {
    for url in [
        "https://{subdomain}/mcp",
        "https://{subdomain}.com/mcp",
        "https://{subdomain}./mcp",
        "https://{subdomain}..example.com/mcp",
        "https://{subdomain}.example.com./mcp",
        "https://{subdomain}.10.1/mcp",
        "https://{subdomain}example.com/mcp",
        "https://{subdomain}-eu.example.com/mcp",
        "https://eu-{subdomain}.example.com/mcp",
        "https://api.{subdomain}.example.com/mcp",
        "https://api.{subdomain}.com/mcp",
        "https://api.example.{subdomain}/mcp",
        "https://{subdomain}.{subdomain}.example.com/mcp",
        "https://api.example.com/{subdomain}",
        "https://{subdomain}.example.com/{subdomain}/mcp",
        "https://api.example.com/mcp?company={subdomain}",
        "https://api.example.com/mcp#{subdomain}",
        "https://{subdomain}@api.example.com/mcp",
        "https://{subdomain}.x@api.example.com/mcp",
        "https://api.example.com:{subdomain}/mcp",
        "https://{subdomain}.example.com:8443/mcp",
        "https://{subdomain}.example.com?x=1",
        "https://{subdomain}.example.com/mcp?x=1",
        "https://{subdomain}.example.com/mcp#x",
        "https://{subdomain}.EXAMPLE.com/mcp",
        "http://{subdomain}.example.com/mcp",
        "{subdomain}://api.example.com/mcp",
    ] {
        let mut manifest = tenant();
        manifest["runtime"]["remote_mcp_url"] = json!(url);
        manifest["permissions"]["network"] = json!(["*.example.com", "api.example.com", "*.com"]);
        refused(manifest.clone(), "which is not a select");
        assert!(parse(manifest).remote_mcp_url(None, &fields(&[("subdomain", "acme")])).is_err(), "{url}");
    }
    for (url, network) in [("https://{subdomain}.example.com/../mcp", "*.example.com"), ("https://{subdomain}.example.com//mcp", "*.example.com"), ("https://{subdomain}.example.com/%2e%2e/mcp", "*.example.com"), ("https://{subdomain}.corp.internal/mcp", "*.corp.internal"), ("https://{subdomain}.printer.local/mcp", "*.printer.local")] {
        let mut manifest = tenant();
        manifest["runtime"]["remote_mcp_url"] = json!(url);
        manifest["permissions"]["network"] = json!([network]);
        assert!(parse(manifest.clone()).check(None, true).is_err(), "{url}");
        assert!(parse(manifest).remote_mcp_url(None, &fields(&[("subdomain", "acme")])).is_err(), "{url}");
    }
}

#[test]
fn a_company_subdomain_needs_its_wildcard_its_pattern_and_a_required_text_field() {
    for network in [json!([]), json!(["example.com"]), json!(["acme.example.com"]), json!(["*.com"]), json!(["*.other.com"]), json!(["*.api.example.com"])] {
        let mut manifest = tenant();
        manifest["permissions"]["network"] = network;
        refused(manifest, "does not name *.example.com");
    }
    for loose in ["^[a-z0-9.-]+$", "^[A-Za-z0-9]{1,63}$", "^[a-z0-9]+$", "^[a-z0-9-]{1,63}$", "^\\S{1,63}$"] {
        let mut manifest = tenant();
        manifest["auth"]["fields"][0]["pattern"] = json!(loose);
        refused(manifest, "one DNS label alone");
    }
    let mut optional = tenant();
    optional["auth"]["fields"][0]["required"] = json!(false);
    refused(optional, "an optional field");
    // A bundle never takes one: its one sign-in goes to every server.
    let mut bundle = tenant();
    bundle["runtime"].as_object_mut().unwrap().remove("remote_mcp_url");
    bundle["runtime"]["remote_mcp_servers"] = json!([{ "id": "one", "url": "https://{subdomain}.example.com/one" }]);
    refused(bundle, "is not a select");
    // Every way in types the same name.
    let mut two = tenant();
    let own = two["auth"]["fields"].clone();
    two["auth"] = json!({ "providers": [{ "id": "a", "name": "A", "flow": "remote_mcp_oauth", "fields": own }, { "id": "b", "name": "B", "flow": "remote_mcp_oauth" }] });
    refused(two, "does not ask for");
}

#[test]
fn a_companys_sign_in_hosts_are_only_those_written_out_whole() {
    assert_eq!(parse(tenant()).tenant_sign_in_hosts(), Some(Vec::new()), "a wildcard names no host");
    let mut shared = tenant();
    shared["permissions"]["network"] = json!(["*.example.com", "login.example.com"]);
    assert_eq!(parse(shared).tenant_sign_in_hosts(), Some(vec!["login.example.com".to_owned()]));
    assert_eq!(parse(remote()).tenant_sign_in_hosts(), None);
    assert_eq!(parse(regional()).tenant_sign_in_hosts(), None);
    assert_eq!(shipped("splunk").tenant_sign_in_hosts(), None, "the member's own server");
}

/// Where a sign-in may go besides the server's own hosts, as the owner is
/// shown it: every host `permissions.network` names but those the address
/// itself leads to.
#[test]
fn a_sign_ins_other_hosts_leave_out_only_those_the_address_leads_to() {
    let on = |mut manifest: Value, url: &str, network: Value| {
        manifest["runtime"]["remote_mcp_url"] = json!(url);
        manifest["permissions"]["network"] = network;
        parse(manifest).sign_in_hosts()
    };
    let none: [&str; 0] = [];
    assert_eq!(parse(remote()).sign_in_hosts(), none, "its own alone");
    assert_eq!(on(remote(), "https://MCP.example.com/mcp", json!(["mcp.example.com", "login.example.net", "*.example.org"])), ["login.example.net", "*.example.org"]);
    // Every region's host is the server's own; a wildcard is said as written.
    let books = "https://books.zohomcp.{region.tld}/mcp/message";
    let network = json!(["books.zohomcp.com", "books.zohomcp.eu", "accounts.example.net", "books.zohomcp.com.au", "*.example.org", "books.zohomcp.jp"]);
    assert_eq!(on(regional(), books, network), ["accounts.example.net", "*.example.org", "books.zohomcp.jp"]);
    assert_eq!(on(regional(), "https://{region}.mcp.example.com/mcp", json!(["*.mcp.example.com", "us.mcp.example.com"])), ["*.mcp.example.com"], "a wildcard is wider than its regions");
    // Two parts of one choice are one option's: a mix no choice leads to is
    // another host, and is said.
    let mut pair = regional();
    pair["auth"]["fields"][0]["options"] = json!([{ "value": "us", "label": "US", "vars": { "sub": "one", "tld": "com" } }, { "value": "eu", "label": "EU", "vars": { "sub": "two", "tld": "eu" } }]);
    assert_eq!(on(pair, "https://{region.sub}.example.{region.tld}/mcp", json!(["one.example.com", "two.example.eu", "one.example.eu"])), ["one.example.eu"]);
    // A bundle's every server is its own.
    let mut bundle = remote();
    bundle["runtime"].as_object_mut().unwrap().remove("remote_mcp_url");
    bundle["runtime"]["remote_mcp_servers"] = json!([{ "id": "one", "url": "https://one.example.com/mcp" }, { "id": "two", "url": "https://two.example.com/mcp" }]);
    bundle["permissions"]["network"] = json!(["one.example.com", "two.example.com", "login.example.com"]);
    assert_eq!(parse(bundle).sign_in_hosts(), ["login.example.com"]);
    // A company's own subdomain: those its sign-in is held to, no wildcard.
    let mut own = tenant();
    own["permissions"]["network"] = json!(["*.example.com", "login.example.com"]);
    let own = parse(own);
    assert_eq!(own.sign_in_hosts(), ["login.example.com"]);
    assert_eq!(Some(own.sign_in_hosts()), own.tenant_sign_in_hosts());
}

#[test]
fn bamboohr_signs_in_at_the_companys_own_address_and_holds_read_only_by_scopes() {
    let bamboo = shipped("bamboohr");
    assert_eq!(bamboo.check(None, true), Ok(()));
    let given = fields(&[("subdomain", "acme"), ("client_id", "the-app")]);
    assert_eq!(bamboo.remote_mcp_url(None, &given).unwrap(), "https://acme.bamboohr.com/api/mcp");
    for bad in not_labels() {
        assert!(bamboo.remote_mcp_url(None, &fields(&[("subdomain", &bad), ("client_id", "the-app")])).is_err(), "{bad:?}");
    }
    assert_eq!(bamboo.permissions.network, ["*.bamboohr.com"]);
    assert_eq!(bamboo.tenant_sign_in_hosts(), Some(Vec::new()));
    let client = bamboo.resolve_remote_mcp_oauth_client(None, &given, &fields(&[("client_secret", "the-secret")]), 1).unwrap();
    assert_eq!((client.registration, client.client_id.as_deref(), client.client_secret.as_deref()), (RemoteMcpClientRegistration::ByoClient, Some("the-app"), Some("the-secret")));
    assert_eq!((client.redirect_uri.as_str(), client.token_endpoint_auth_method, client.read_only_enforcement), ("http://localhost:51134/callback", Some(TokenEndpointAuthMethod::ClientSecretPost), ReadOnlyEnforcement::OauthScopes));
    let read = bamboo.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    let standard = bamboo.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert!(read.len() == 23 && read.iter().all(|scope| !scope.ends_with(".write")), "{read:?}");
    assert_eq!(standard[..read.len()], read[..], "Standard is Read-only and the writes");
    assert_eq!(standard[read.len()..], ["employee.write", "time_off.write", "time_off:requests.write", "goal.write", "hiring:applications.write"]);
}

// ------------------------------------------------------- remote_mcp_url

#[test]
fn a_remote_mcp_url_is_filled_from_a_selects_options_alone() {
    passes(regional());
    let manifest = parse(regional());
    assert_eq!(manifest.remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://books.zohomcp.com/mcp/message", "the default region");
    assert_eq!(manifest.remote_mcp_url(None, &fields(&[("region", "eu")])).unwrap(), "https://books.zohomcp.eu/mcp/message");
    assert_eq!(manifest.remote_mcp_url(None, &fields(&[("region", "au")])).unwrap(), "https://books.zohomcp.com.au/mcp/message");
    for bad in ["sg", "com", "evil.example.com/x", "", "us\n"] {
        assert!(manifest.remote_mcp_url(None, &fields(&[("region", bad)])).is_err(), "{bad:?}");
    }
    assert!(manifest.remote_mcp_url(None, &fields(&[("other", "x")])).is_err(), "a field it does not ask for");
    // A static address reads as it always did.
    assert_eq!(parse(remote()).remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://mcp.example.com/mcp");
    // A whole select fills it too.
    let mut whole = regional();
    whole["runtime"]["remote_mcp_url"] = json!("https://{region}.mcp.example.com/mcp");
    passes(whole.clone());
    assert_eq!(parse(whole).remote_mcp_url(None, &fields(&[("region", "eu")])).unwrap(), "https://eu.mcp.example.com/mcp");
}

#[test]
fn a_remote_mcp_url_never_takes_a_typed_value_or_a_secret() {
    let typed = |kind: &str| {
        let mut manifest = remote();
        manifest["runtime"]["remote_mcp_url"] = json!("https://{site}/mcp");
        manifest["auth"]["fields"] = json!([{ "name": "site", "label": "Site", "type": kind }]);
        manifest
    };
    for kind in ["text", "url", "host", "email"] {
        refused(typed(kind), "is not a select");
    }
    let mut secret = remote();
    secret["runtime"]["remote_mcp_url"] = json!("https://{token}.example.com/mcp");
    secret["auth"]["secrets"] = json!([{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }]);
    refused(secret, "does not ask for as a field");
    let mut unknown = remote();
    unknown["runtime"]["remote_mcp_url"] = json!("https://{nowhere}.example.com/mcp");
    refused(unknown, "does not ask for as a field");
    let mut stray = regional();
    stray["runtime"]["remote_mcp_url"] = json!("https://books.zohomcp.{region.tld}/mcp/{x");
    refused(stray, "brace");
    let mut missing_var = regional();
    missing_var["runtime"]["remote_mcp_url"] = json!("https://books.zohomcp.{region.host}/mcp/message");
    refused(missing_var, "region.host");
}

#[test]
fn every_value_a_remote_mcp_url_can_take_is_a_plain_public_host_piece() {
    for (bad, words) in [
        ("evil.example.com/x", "plain DNS name piece"),
        ("a..b", "plain DNS name piece"),
        (".com", "plain DNS name piece"),
        ("com.", "plain DNS name piece"),
        ("com@evil", "plain DNS name piece"),
        ("com:8443", "plain DNS name piece"),
        ("", "plain DNS name piece"),
    ] {
        let mut manifest = regional();
        manifest["auth"]["fields"][0]["options"][1]["vars"]["tld"] = json!(bad);
        refused(manifest, words);
    }
    // Each address it can read as is held as the hub holds it when it calls.
    for (template, tld) in [("https://mcp.{region.tld}/mcp", "local"), ("https://mcp.{region.tld}/mcp", "internal"), ("https://{region.tld}/mcp", "localhost"), ("https://{region.tld}/mcp", "10.0.0.1")] {
        let mut manifest = regional();
        manifest["runtime"]["remote_mcp_url"] = json!(template);
        manifest["auth"]["fields"][0]["options"][1]["vars"]["tld"] = json!(tld);
        let wrong = parse(manifest).check(None, true).expect_err(tld);
        assert!(wrong.iter().any(|w| w.contains("runtime.remote_mcp_url")), "{tld}: {wrong:?}");
    }
}

// ----------------------------------------------------- remote_mcp_oauth

#[test]
fn remote_mcp_oauth_is_only_for_its_flow() {
    let mut none = remote();
    none["auth"] = json!({ "flow": "none", "remote_mcp_oauth": {} });
    refused(none, "remote_mcp_oauth is only for flow remote_mcp_oauth");
    passes(with_oauth(json!({})));
}

#[test]
fn each_registration_has_what_it_needs() {
    passes(with_oauth(json!({ "registration": "byo_client", "client_id": "pill-app" })));
    passes(with_oauth(json!({ "registration": "cimd", "cimd_url": "https://pill.dev/oauth/client.json" })));
    passes(with_oauth(json!({ "registration": "cimd", "cimd_url": "https://pill.dev/oauth/client.json", "token_endpoint_auth_method": "none" })));
    passes(with_oauth(json!({ "registration": "dcr" })));
    passes(with_oauth(json!({ "cimd_url": "https://pill.dev/oauth/client.json" })));
    refused(with_oauth(json!({ "registration": "byo_client" })), "byo_client needs client_id");
    refused(with_oauth(json!({ "registration": "byo_client", "client_id": "a", "cimd_url": "https://pill.dev/c.json" })), "leave cimd_url out");
    refused(with_oauth(json!({ "registration": "cimd" })), "cimd needs cimd_url");
    refused(with_oauth(json!({ "registration": "cimd", "cimd_url": "https://pill.dev/c.json", "client_id": "x" })), "leave client_id out");
    refused(with_oauth(json!({ "registration": "cimd", "cimd_url": "https://pill.dev/c.json", "token_endpoint_auth_method": "client_secret_post" })), "public client");
    refused(with_oauth(json!({ "registration": "dcr", "client_id": "x" })), "registers a client of its own");
}

#[test]
fn a_client_secret_is_only_ever_a_text_secret_of_the_way() {
    let byo = |secret: &str, kind: &str| {
        let mut manifest = with_oauth(json!({ "registration": "byo_client", "client_id": "{client_id}", "client_secret": secret }));
        manifest["auth"]["fields"] = json!([{ "name": "client_id", "label": "Client ID" }]);
        manifest["auth"]["secrets"] = json!([{ "name": "client_secret", "env": "EXAMPLE_CLIENT_SECRET", "label": "Client secret", "kind": kind }]);
        manifest
    };
    passes(byo("{client_secret}", "text"));
    refused(byo("s3cr3t-literal", "text"), "a secret written in the manifest");
    refused(byo("{client_secret}", "file"), "not a text secret");
    refused(byo("{client_id}", "text"), "not a text secret");
    let mut no_id = byo("{client_secret}", "text");
    no_id["auth"]["remote_mcp_oauth"] = json!({ "client_secret": "{client_secret}" });
    refused(no_id, "give client_id too");
    let mut bad_id = byo("{client_secret}", "text");
    bad_id["auth"]["remote_mcp_oauth"]["client_id"] = json!("{nope}");
    refused(bad_id, "not a non-secret field");
    let mut half = byo("{client_secret}", "text");
    half["auth"]["remote_mcp_oauth"]["client_id"] = json!("app-{client_id}");
    refused(half, "one field of this way, whole");
    let mut none_with_secret = byo("{client_secret}", "text");
    none_with_secret["auth"]["remote_mcp_oauth"]["token_endpoint_auth_method"] = json!("none");
    refused(none_with_secret, "sends no secret");
    refused(with_oauth(json!({ "client_id": "a", "token_endpoint_auth_method": "client_secret_basic" })), "client_secret is not given");
}

#[test]
fn a_redirect_is_this_machine_or_a_public_https_address() {
    for ok in ["http://127.0.0.1/", "http://127.0.0.1:51122/", "http://localhost:8080/callback", "http://[::1]:3000/", "http://127.0.0.1", "https://pill.dev/oauth/back"] {
        assert_eq!(check_remote_mcp_redirect_uri("redirect_uri", ok), Ok(()), "{ok}");
        passes(with_oauth(json!({ "redirect_uri": ok })));
    }
    for bad in [
        "http://evil.example.com/",
        "http://127.0.0.2/",
        "http://127.0.0.1:0/",
        "http://127.0.0.1:65536/",
        "http://127.0.0.1:80x/",
        "http://user@127.0.0.1/",
        "http://127.0.0.1/?a=1",
        "http://127.0.0.1/#frag",
        "https://pill.dev/back#frag",
        "https://10.0.0.1/back",
        "https://localhost/back",
        "ftp://127.0.0.1/",
        "http://127.0.0.1/a b",
        "http://[::1]x/",
    ] {
        assert!(check_remote_mcp_redirect_uri("redirect_uri", bad).is_err(), "{bad}");
        refused(with_oauth(json!({ "redirect_uri": bad })), "redirect_uri");
    }
}

#[test]
fn a_cimd_address_is_a_document_of_its_own() {
    for ok in ["https://pill.dev/oauth/client.json", "https://pill.dev/c", "https://clients.pill.dev/a/b-c_d.json"] {
        assert_eq!(check_cimd_url("cimd_url", ok), Ok(()), "{ok}");
    }
    for bad in ["https://pill.dev", "https://pill.dev/", "https://pill.dev/c?x=1", "https://pill.dev/c#f", "https://pill.dev/a/../c", "https://pill.dev/./c", "https://pill.dev/%2E%2E/c", "https://pill.dev/a%2fb", "https://pill.dev//c", "https://pill.dev/a//c", "https://pill.dev/a%5cb", "https://pill.dev/a%5Cb", "https://pill.dev/%252e%252e/c", "https://pill.dev/a%252fb", "https://pill.dev/a%255cb", "http://pill.dev/c", "https://127.0.0.1/c", "https://pill.local/c", "https://{h}/c"] {
        assert!(check_cimd_url("cimd_url", bad).is_err(), "{bad}");
    }
    refused(with_oauth(json!({ "cimd_url": "https://pill.dev/" })), "cimd_url");
}

#[test]
fn read_only_held_by_scopes_needs_read_only_offered_and_its_own_scopes() {
    let levels = json!({ "read_only": ["files.read"], "standard": ["files.read", "files.write"] });
    passes(with_oauth(json!({ "scopes": levels, "read_only_enforcement": "both" })));
    passes(with_oauth(json!({ "scopes": levels, "read_only_enforcement": "oauth_scopes" })));
    passes(with_oauth(json!({ "scopes": ["a", "b"] })));
    refused(with_oauth(json!({ "scopes": ["files.read"], "read_only_enforcement": "both" })), "needs scopes per level");
    refused(with_oauth(json!({ "scopes": { "standard": ["x"] }, "read_only_enforcement": "oauth_scopes" })), "needs scopes per level");
    let mut standard_only = with_oauth(json!({ "scopes": levels, "read_only_enforcement": "both" }));
    standard_only["runtime"]["capability_tiers"] = json!(["standard"]);
    refused(standard_only, "does not offer read_only");
    refused(with_oauth(json!({ "scopes": { "admin": ["x"] } })), "does not offer");
    refused(with_oauth(json!({ "scopes": ["two words"] })), "not one OAuth scope");
    refused(with_oauth(json!({ "scopes": ["a", "a"] })), "scopes");
    refused(with_oauth(json!({ "scopes": { "read_only": [] } })), "lists nothing at read_only");
    // Tool annotations need nothing more.
    passes(with_oauth(json!({ "read_only_enforcement": "tool_annotations" })));
    // An unknown key is refused when read.
    assert!(IntegrationManifest::from_value(with_oauth(json!({ "client_secrets": "x" }))).is_err());
}

#[test]
fn a_spec_round_trips_and_defaults_to_auto() {
    let spec: RemoteMcpOauthSpec = serde_json::from_value(json!({})).unwrap();
    assert_eq!(spec.registration, RemoteMcpClientRegistration::Auto);
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::ToolAnnotations);
    assert!(!spec.require_granted_scope);
    assert_eq!(spec.scopes, OauthScopes::default());
    assert_eq!(serde_json::to_value(&spec).unwrap(), json!({}));
    let full = json!({
        "registration": "byo_client",
        "client_id": "{client_id}",
        "client_secret": "{client_secret}",
        "redirect_uri": "http://127.0.0.1:51122/",
        "token_endpoint_auth_method": "client_secret_basic",
        "scopes": { "read_only": ["r"], "standard": ["r", "w"] },
        "read_only_enforcement": "both",
        "token_audiences": ["https://id.example.com/resources"],
        "require_granted_scope": true
    });
    let spec: RemoteMcpOauthSpec = serde_json::from_value(full.clone()).unwrap();
    assert_eq!(spec.token_audiences, vec!["https://id.example.com/resources"]);
    assert!(spec.require_granted_scope);
    assert_eq!(spec.token_endpoint_auth_method, Some(TokenEndpointAuthMethod::ClientSecretBasic));
    assert_eq!(serde_json::to_value(&spec).unwrap(), full);
}

// ------------------------------------------------- resolving one profile

#[test]
fn one_profiles_client_is_resolved_from_its_fields_and_sealed_secrets() {
    let mut manifest = with_oauth(json!({ "client_id": "{client_id}", "client_secret": "{client_secret}", "redirect_uri": "{redirect}" }));
    manifest["auth"]["fields"] = json!([{ "name": "client_id", "label": "Client ID" }, { "name": "redirect", "label": "Redirect", "required": false }]);
    manifest["auth"]["secrets"] = json!([{ "name": "client_secret", "env": "EXAMPLE_CLIENT_SECRET", "label": "Client secret" }]);
    passes(manifest.clone());
    let manifest = parse(manifest);
    let secrets: BTreeMap<String, String> = [("client_secret".to_owned(), "hunter2".to_owned())].into();
    let client = manifest.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", "member-app"), ("redirect", "http://localhost:9999/cb")]), &secrets, 51122).unwrap();
    assert_eq!(client.client_id.as_deref(), Some("member-app"));
    assert_eq!(client.client_secret.as_deref(), Some("hunter2"));
    assert_eq!(client.redirect_uri, "http://localhost:9999/cb");
    assert!(!format!("{client:?}").contains("hunter2"), "the secret never shows");
    // A redirect a field gives is checked like a written one.
    assert!(manifest.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", "a"), ("redirect", "http://evil.example.com/")]), &secrets, 1).is_err());
    // A secret missing from the sealed map is named, never shown.
    let why = manifest.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", "a"), ("redirect", "http://127.0.0.1:1/")]), &BTreeMap::new(), 1).unwrap_err();
    assert!(why.contains("client_secret") && !why.contains("hunter2"), "{why}");
    // A secret is never read from a profile's fields.
    assert!(manifest.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", "a"), ("client_secret", "x")]), &secrets, 1).is_err());
    // The default redirect is a loopback on the port given.
    let plain = parse(remote());
    let client = plain.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert_eq!((client.redirect_uri.as_str(), client.registration, client.client_id.as_ref()), ("http://127.0.0.1:51122/", RemoteMcpClientRegistration::Auto, None));
    assert!(plain.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 0).is_err());
}

// ------------------------------------------------------- shipped entries

const NINE: [(&str, &str, &str); 9] = [
    ("us", "com", "mcp.zoho.com"),
    ("eu", "eu", "mcp.zoho.eu"),
    ("in", "in", "mcp.zoho.in"),
    ("au", "com.au", "mcp.zoho.com.au"),
    ("ca", "ca", "mcp.zohocloud.ca"),
    ("sa", "sa", "mcp.zoho.sa"),
    ("jp", "jp", "mcp.zoho.jp"),
    ("ae", "ae", "mcp.zoho.ae"),
    ("uk", "uk", "mcp.zoho.uk"),
];

#[test]
fn every_zoho_app_reaches_each_live_data_center_and_lists_its_hosts() {
    // Zoho Cliq runs as Pill's own REST helper now, signed in by the hub
    // (`oauth_pkce`): `integration_manifest.rs` holds its nine data centers.
    for (app, singapore) in [("books", false), ("crm", true), ("desk", true), ("mail", true), ("projects", false), ("workdrive", false)] {
        let manifest = shipped(&format!("zoho-{app}"));
        assert_eq!(manifest.check(None, true), Ok(()), "{app}");
        assert_eq!(manifest.runtime.capability_tiers, vec![CapabilityTier::Standard], "{app}: no Read-only level without a vendor-held one");
        assert_eq!(manifest.runtime.remote_mcp_url.as_deref(), Some(format!("https://{app}.zohomcp.{{region.tld}}/mcp/message").as_str()));
        let network = &manifest.permissions.network;
        let mut regions: Vec<(&str, &str, &str)> = NINE.to_vec();
        if singapore {
            regions.push(("sg", "sg", "mcp.zoho.sg"));
        }
        assert_eq!(manifest.auth.fields[0].options.len(), regions.len(), "{app}");
        assert_eq!(network.len(), regions.len() * 2, "{app}: {network:?}");
        for (region, tld, sign_in) in &regions {
            let url = manifest.remote_mcp_url(None, &fields(&[("region", region)])).unwrap();
            assert_eq!(url, format!("https://{app}.zohomcp.{tld}/mcp/message"));
            assert!(network.contains(&format!("{app}.zohomcp.{tld}")), "{app} {tld}");
            assert!(network.contains(&sign_in.to_string()), "{app} {sign_in}");
        }
        assert_eq!(manifest.remote_mcp_url(None, &BTreeMap::new()).unwrap(), format!("https://{app}.zohomcp.com/mcp/message"), "{app}: US by default");
        if !singapore {
            assert!(manifest.remote_mcp_url(None, &fields(&[("region", "sg")])).is_err(), "{app}: Singapore is not live");
        }
        assert!(!network.iter().any(|host| host == "mcp.zoho.ca"), "{app}: Canada signs in on zohocloud.ca");
        assert_eq!(manifest.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap(), Vec::<String>::new(), "{app}: the server's own scopes");
        assert!(manifest.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).is_err(), "{app}");
    }
}

#[test]
fn run_cloud_and_courtlistener_hold_read_only_by_scopes_and_annotations() {
    let run = shipped("run-cloud");
    assert_eq!(run.check(None, true), Ok(()));
    assert_eq!(run.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap(), vec!["simulators.read", "apps.read", "builds.read", "offline_access"]);
    let standard = run.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    for scope in ["simulators.write", "apps.write", "builds.write", "offline_access"] {
        assert!(standard.iter().any(|s| s == scope), "{scope}");
    }
    assert!(run.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "no admin level");
    let court = shipped("courtlistener");
    assert_eq!(court.check(None, true), Ok(()));
    let read_only = court.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    assert!(!read_only.iter().any(|s| s == "wiki"), "Read-only never asks for the wiki scope");
    assert!(court.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap().iter().any(|s| s == "wiki"));
    for manifest in [&run, &court] {
        let spec = manifest.auth.remote_mcp_oauth.as_ref().unwrap();
        assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::Both);
        let client = manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
        assert_eq!((client.registration, client.redirect_uri.as_str()), (RemoteMcpClientRegistration::Auto, "http://127.0.0.1:51122/"));
    }
}

/// Gusto: dynamic registration on each environment's own host, Read-only
/// held by its 20 read scopes, and no scope at any level that moves money,
/// changes where it goes, or that the server never advertised.
#[test]
fn gusto_holds_read_only_by_scopes_and_never_asks_to_move_money() {
    let gusto = shipped("gusto");
    assert_eq!(gusto.id, "dev.pill.gusto");
    assert_eq!(gusto.check(None, true), Ok(()));
    let spec = gusto.auth.remote_mcp_oauth.as_ref().unwrap();
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::OauthScopes);
    let client = gusto.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert_eq!((client.registration, client.client_id), (RemoteMcpClientRegistration::Auto, None));

    let read_only = gusto.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    assert_eq!(read_only.len(), 20);
    assert!(read_only.iter().all(|scope| scope.ends_with(":read")), "{read_only:?}");
    let standard = gusto.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert_eq!(standard[..20], read_only[..], "Standard keeps every read");
    assert_eq!(
        standard[20..],
        ["companies:write", "company_reports:write", "compensations:write", "contractors:write", "employees:write", "payrolls:write", "salary_estimates:write", "time_sheet:write"]
    );
    assert!(gusto.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "no admin level");
    for never in [
        "payrolls:run",
        "contractor_payments:write",
        "company_bank_accounts:write",
        "company_federal_taxes:write",
        "signatories:manage",
        "business_formations:manage",
        "webhook_subscriptions:read",
        "webhook_subscriptions:write",
        "secure_gusto_session:create",
        "offline_access",
    ] {
        assert!(!standard.iter().any(|scope| scope == never), "{never}");
    }

    for (given, url) in [(None, "https://mcp.api.gusto.com/"), (Some("production"), "https://mcp.api.gusto.com/"), (Some("sandbox"), "https://mcp.api.gusto-demo.com/")] {
        let set = given.map(|value| fields(&[("environment", value)])).unwrap_or_default();
        assert_eq!(gusto.remote_mcp_url(None, &set).unwrap(), url, "{given:?}");
    }
}

/// Rippling: one address, a public client by dynamic registration, both
/// scopes named (its metadata names none to a sign-in), and no Read-only
/// level, since every action runs through one general tool.
#[test]
fn rippling_names_its_scopes_and_offers_standard_alone() {
    let rippling = shipped("rippling");
    assert_eq!(rippling.id, "dev.pill.rippling");
    assert_eq!(rippling.check(None, true), Ok(()));
    assert_eq!(rippling.runtime.capability_tiers, vec![CapabilityTier::Standard]);
    assert_eq!(rippling.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap(), vec!["mcp", "offline_access"]);
    assert!(rippling.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).is_err(), "no Read-only level");
    let client = rippling.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert_eq!((client.registration, client.client_id), (RemoteMcpClientRegistration::Auto, None));
    assert_eq!(rippling.remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://mcpgateway.rippling.com/api/v2/unified/mcp");
}

#[test]
fn pagerduty_signs_in_with_the_members_own_app_and_holds_read_only_by_scopes() {
    let pagerduty = shipped("pagerduty");
    assert_eq!(pagerduty.check(None, true), Ok(()));
    // One server per service region, each pinned by the select's own options.
    for (region, host) in [("us", "mcp.pagerduty.com"), ("eu", "mcp.eu.pagerduty.com")] {
        assert_eq!(pagerduty.remote_mcp_url(None, &fields(&[("region", region)])).unwrap(), format!("https://{host}/mcp"));
    }
    assert!(pagerduty.remote_mcp_url(None, &fields(&[("region", "evil.example.com")])).is_err());
    // Read-only never asks for a write; Standard asks for all Read-only
    // does and the writes beside it.
    let read_only = pagerduty.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    assert!(!read_only.is_empty() && read_only.iter().all(|s| s.ends_with(".read")), "{read_only:?}");
    let standard = pagerduty.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert!(read_only.iter().all(|s| standard.contains(s)), "{standard:?}");
    for scope in ["incidents.write", "schedules.write", "services.write", "incident_workflows:instances.write"] {
        assert!(standard.iter().any(|s| s == scope), "{scope}");
        assert!(!read_only.iter().any(|s| s == scope), "Read-only never asks for {scope}");
    }
    assert!(pagerduty.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "no admin level");
    assert_eq!(pagerduty.permissions.network, vec!["mcp.pagerduty.com", "mcp.eu.pagerduty.com", "app.pagerduty.com"]);
    // The member's own client ID and sealed client secret, sent in the
    // form, with the fixed redirect registered on their app.
    let spec = pagerduty.auth.remote_mcp_oauth.as_ref().unwrap();
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::OauthScopes);
    let id = "1a2b3c4d-0000-4000-8000-0123456789ab";
    let secrets: BTreeMap<String, String> = [("client_secret".to_owned(), "hunter2".to_owned())].into();
    let client = pagerduty.resolve_remote_mcp_oauth_client(None, &fields(&[("region", "eu"), ("client_id", id)]), &secrets, 51122).unwrap();
    assert_eq!(client.registration, RemoteMcpClientRegistration::ByoClient);
    assert_eq!(client.client_id.as_deref(), Some(id));
    assert_eq!(client.client_secret.as_deref(), Some("hunter2"));
    assert_eq!(client.redirect_uri, "http://localhost:51130/callback");
    assert_eq!(pagerduty.setup_steps[1].copy.as_deref(), Some("{redirect_uri}"), "the setup step gives the redirect the member registers");
    assert_eq!(client.token_endpoint_auth_method, Some(TokenEndpointAuthMethod::ClientSecretPost));
    assert!(!format!("{client:?}").contains("hunter2"), "the secret never shows");
    // No client ID, one its pattern refuses, or no client secret, and the sign-in does not start.
    assert!(pagerduty.resolve_remote_mcp_oauth_client(None, &fields(&[("region", "eu"), ("client_id", "not an id")]), &secrets, 51122).is_err());
    assert!(pagerduty.resolve_remote_mcp_oauth_client(None, &fields(&[("region", "eu")]), &secrets, 51122).is_err());
    assert!(pagerduty.resolve_remote_mcp_oauth_client(None, &fields(&[("region", "eu"), ("client_id", id)]), &BTreeMap::new(), 51122).is_err());
}

/// A field for an app the member makes says what to tick by level, held to
/// a secret's own rules.
#[test]
fn a_fields_permissions_are_listed_by_level_as_a_secrets_are() {
    let with = |permissions: Value| {
        let mut manifest = remote();
        manifest["auth"]["fields"] = json!([{ "name": "client_id", "label": "Client ID", "create_url": "https://example.com/apps", "permissions": permissions }]);
        manifest
    };
    passes(with(json!({ "read_only": ["things:read"], "standard": ["things:read", "things:write"] })));
    passes(with(json!({ "standard": ["things:write"] })));
    for (permissions, words) in [
        (json!({}), "lists nothing at any level"),
        (json!({ "read_only": [] }), "lists nothing at read_only"),
        (json!({ "read_only": ["things:read", " "] }), "has an empty entry"),
        (json!({ "standard": ["things:read", "things:read"] }), "twice"),
        (json!({ "admin": ["everything"] }), "a level runtime.capability_tiers does not offer"),
    ] {
        refused(with(permissions), words);
    }
    for unreadable in [json!(["things:read"]), json!({ "owner": ["x"] }), json!({ "read_only": "things:read" })] {
        assert!(IntegrationManifest::from_value(with(unreadable.clone())).is_err(), "{unreadable}");
    }
    // Kept as written, and left out where there are none.
    let kept = serde_json::to_value(parse(with(json!({ "read_only": ["things:read"] })))).unwrap();
    assert_eq!(kept["auth"]["fields"][0]["permissions"], json!({ "read_only": ["things:read"] }));
    assert!(serde_json::to_value(parse(regional())).unwrap()["auth"]["fields"][0].get("permissions").is_none());
}

/// Canva, Miro and Calendly register a public client on the fly. None of
/// them holds a Read-only grant by scopes (each grants writes whatever is
/// asked for), so each vendor's own tool annotations do.
#[test]
fn canva_miro_and_calendly_register_on_the_fly_and_hold_read_only_by_annotations() {
    for (folder, url, network) in [
        ("canva", "https://mcp.canva.com/mcp", vec!["mcp.canva.com"]),
        ("miro", "https://mcp.miro.com/", vec!["mcp.miro.com"]),
        ("calendly", "https://mcp.calendly.com/", vec!["mcp.calendly.com", "calendly.com"]),
    ] {
        let manifest = shipped(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.remote_mcp_url(None, &BTreeMap::new()).unwrap(), url);
        assert_eq!(manifest.permissions.network, network, "{folder}");
        assert_eq!(manifest.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard], "{folder}");
        assert!(manifest.auth.fields.is_empty() && manifest.auth.secrets.is_empty(), "{folder}: nothing to type");
        let client = manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51180).unwrap();
        assert_eq!((client.registration, client.client_id.as_deref(), client.client_secret.as_deref()), (RemoteMcpClientRegistration::Dcr, None, None), "{folder}");
        assert_eq!(client.read_only_enforcement, ReadOnlyEnforcement::ToolAnnotations, "{folder}");
        assert!(client.token_audiences.is_empty(), "{folder}");
        // Where the browser can land on a loopback page, the steps say so.
        assert!(manifest.setup_steps.iter().any(|step| step.text.contains("does not load") && step.text.contains("paste it into Pill")), "{folder}");
    }
    // Canva refuses an https callback only once the browser is there, so
    // its address is pinned; the other two take the hub's own.
    let pinned = |folder: &str| shipped(folder).auth.remote_mcp_oauth.unwrap().redirect_uri;
    assert_eq!(pinned("canva").as_deref(), Some("http://127.0.0.1:51180/"));
    assert_eq!((pinned("miro"), pinned("calendly")), (None, None));
    // Canva is still asked for no more than its level needs.
    let canva = shipped("canva");
    let read_only = canva.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    let standard = canva.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert_eq!((read_only.len(), standard.len()), (10, 16));
    assert!(read_only.iter().all(|scope| scope.ends_with(":read") && standard.contains(scope)), "{read_only:?}");
    // Miro and Calendly refuse or ignore a narrower ask: none is made.
    for folder in ["miro", "calendly"] {
        assert_eq!(shipped(folder).remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap(), Vec::<String>::new(), "{folder}: the server's own");
    }
}

/// Attio's tokens name the root of its server's own origin, not the server's
/// whole address: listed, on a host the manifest reaches, and taken because
/// Pill ships the manifest.
#[test]
fn attio_lists_the_root_of_its_servers_origin_as_a_built_ins_alone() {
    let attio = shipped("attio");
    assert_eq!(attio.runtime.remote_mcp_url.as_deref(), Some("https://mcp.attio.com/mcp"));
    assert!(attio.permissions.allows("mcp.attio.com") && attio.permissions.allows("app.attio.com"));
    let resolve = |manifest: &IntegrationManifest| manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    let client = resolve(&attio);
    assert_eq!((client.token_audiences.as_slice(), client.allow_resource_origin_audiences), (&["https://mcp.attio.com".to_owned()][..], true));
    assert!(format!("{client:?}").contains("allow_resource_origin_audiences: true"));
    let mut own = serde_json::to_value(&attio).unwrap();
    own["built_in"] = json!(false);
    let own: IntegrationManifest = serde_json::from_value(own).unwrap();
    let client = resolve(&own);
    assert_eq!((client.token_audiences.len(), client.allow_resource_origin_audiences), (1, false), "never a plugin of the owner's");
}

/// Zoom takes a loopback redirect from an app's public client alone: the
/// member's own public client ID, PKCE and no secret. Its tokens name
/// `https://oauth.zoom.us`, which counts because Pill ships the manifest.
#[test]
fn zoom_signs_in_with_the_members_public_client_and_holds_read_only_by_scopes() {
    let zoom = shipped("zoom");
    assert_eq!(zoom.check(None, true), Ok(()));
    assert_eq!(zoom.remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://mcp.zoom.us/mcp/meeting/streamable");
    assert_eq!(zoom.permissions.network, vec!["mcp.zoom.us", "zoom.us", "oauth.zoom.us"]);
    assert!(zoom.auth.secrets.is_empty(), "a public client has no secret");
    let id = "AbC_dEf-123456789012";
    let client = zoom.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", id)]), &BTreeMap::new(), 9).unwrap();
    assert_eq!((client.registration, client.client_id.as_deref(), client.client_secret.as_deref()), (RemoteMcpClientRegistration::ByoClient, Some(id), None));
    assert_eq!(client.token_endpoint_auth_method, Some(TokenEndpointAuthMethod::None));
    let redirect = "http://127.0.0.1:51138/callback";
    assert_eq!(client.redirect_uri, redirect, "fixed, whatever port the hub offers");
    assert!(zoom.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 9).is_err(), "no client id, no sign-in");
    // Read-only: four read scopes, and only where Zoom says what it granted.
    assert_eq!((client.read_only_enforcement, client.require_granted_scope), (ReadOnlyEnforcement::OauthScopes, true));
    let read_only = zoom.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    assert_eq!(read_only, vec!["meeting:read:search", "meeting:read:assets", "cloud_recording:read:list_user_recordings", "cloud_recording:read:content"]);
    let standard = zoom.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert_eq!(standard[..4], read_only[..]);
    assert_eq!(standard[4..], ["meeting:write:meeting", "meeting:update:meeting", "meeting:delete:meeting", "meeting:update:in_meeting_controls"]);
    // One setup step asks for the address and offers it to copy; the
    // scopes are the field's, listed under the steps.
    let asks: Vec<_> = zoom.setup_steps.iter().filter(|step| step.copy.as_deref() == Some("{redirect_uri}")).collect();
    assert_eq!(asks.len(), 1, "{:?}", zoom.setup_steps);
    assert!(asks[0].text.ends_with("Redirect URL:"), "{:?}", asks[0]);
    assert!(standard.iter().all(|scope| zoom.setup_steps.iter().all(|step| !step.text.contains(scope.as_str()))), "{:?}", zoom.setup_steps);
    // The one field says where the address is, for a client that draws no
    // setup step, and has the scopes by level: the very ones the sign-in asks
    // for, at every level.
    let field = &zoom.auth.fields[0];
    assert!(field.create_note.as_deref().is_some_and(|note| note.contains("the address Pill shows")), "{:?}", field.create_note);
    let ticked = field.permissions.as_ref().expect("the scopes to add to the app");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
        assert_eq!(ticked.at(tier).to_vec(), zoom.remote_mcp_oauth_scopes(None, tier).unwrap_or_default(), "{}: what the sheet lists is what the sign-in asks for", tier.as_str());
    }
    assert_eq!((ticked.at(CapabilityTier::ReadOnly).len(), ticked.at(CapabilityTier::Standard).len()), (4, 8));
    // The audience on a subdomain of the issuer: a built-in's alone.
    assert_eq!((client.token_audiences.as_slice(), client.allow_issuer_subdomain_audiences), (&["https://oauth.zoom.us".to_owned()][..], true));
    let mut own = serde_json::to_value(&zoom).unwrap();
    own["built_in"] = json!(false);
    let own: IntegrationManifest = serde_json::from_value(own).unwrap();
    assert!(!own.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", id)]), &BTreeMap::new(), 9).unwrap().allow_issuer_subdomain_audiences, "never a plugin of the owner's");
    // No other built-in has the member register the same address.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    for entry in std::fs::read_dir(root).unwrap() {
        let folder = entry.unwrap().file_name().into_string().unwrap();
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(&folder).join("pill-plugin.json")).unwrap_or_default();
        assert!(folder == "zoom" || !text.contains(":51138"), "{folder} also pins port 51138");
    }
}

#[test]
fn pandadoc_reaches_its_two_regions_and_holds_read_only_by_scopes_and_annotations() {
    let pandadoc = shipped("pandadoc");
    assert_eq!(pandadoc.check(None, true), Ok(()));
    // One server per region, each pinned by the select's own options.
    for (region, host) in [("us", "mcp.pandadoc.com"), ("eu", "mcp.pandadoc.eu")] {
        assert_eq!(pandadoc.remote_mcp_url(None, &fields(&[("region", region)])).unwrap(), format!("https://{host}/v1/mcp"));
    }
    for region in ["uk", "evil.example.com"] {
        assert!(pandadoc.remote_mcp_url(None, &fields(&[("region", region)])).is_err(), "{region}");
    }
    assert_eq!(pandadoc.permissions.network, vec!["mcp.pandadoc.com", "app.pandadoc.com", "mcp.pandadoc.eu", "app.pandadoc.eu"]);
    // Read-only never asks to write, edit or send.
    assert_eq!(pandadoc.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap(), vec!["read", "documents:read"]);
    assert_eq!(pandadoc.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap(), vec!["read", "write", "documents:read", "documents:edit", "documents:send"]);
    assert!(pandadoc.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "no admin level");
    let spec = pandadoc.auth.remote_mcp_oauth.as_ref().unwrap();
    assert_eq!(spec.read_only_enforcement(), ReadOnlyEnforcement::Both);
    // Nothing to type: the hub registers its own public client.
    let client = pandadoc.resolve_remote_mcp_oauth_client(None, &fields(&[("region", "eu")]), &BTreeMap::new(), 51122).unwrap();
    assert_eq!((client.registration, client.redirect_uri.as_str()), (RemoteMcpClientRegistration::Auto, "http://127.0.0.1:51122/"));
    assert_eq!((client.client_id, client.client_secret), (None, None));
}

#[test]
fn xero_signs_in_with_the_members_pkce_app_and_holds_read_only_by_scopes() {
    let xero = shipped("xero");
    assert_eq!(xero.check(None, true), Ok(()));
    assert_eq!(xero.remote_mcp_url(None, &BTreeMap::new()).unwrap(), "https://api.xero.com/mcp/v1");
    // The member's own PKCE app: a public client, at the one redirect
    // address they register with Xero. Xero matches redirects exactly and
    // refuses http://127.0.0.1, so it is localhost.
    let id = "91E5715B1199038080D6D0296EBC1648";
    let client = xero.resolve_remote_mcp_oauth_client(None, &fields(&[("client_id", id)]), &BTreeMap::new(), 9).unwrap();
    assert_eq!(client.registration, RemoteMcpClientRegistration::ByoClient);
    assert_eq!(client.client_id.as_deref(), Some(id));
    assert_eq!(client.client_secret, None);
    assert_eq!(client.redirect_uri, "http://localhost:51122/", "fixed, whatever port the hub offers");
    assert_eq!(check_remote_mcp_redirect_uri("redirect_uri", &client.redirect_uri), Ok(()));
    assert_eq!(client.token_endpoint_auth_method, Some(TokenEndpointAuthMethod::None));
    assert_eq!(client.read_only_enforcement, ReadOnlyEnforcement::OauthScopes);
    // Xero mints every access token for its identity server's audience.
    assert_eq!(client.token_audiences, vec!["https://identity.xero.com/resources"]);
    assert!(xero.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 9).is_err(), "no client id, no sign-in");
    // The page the app is made on, then what goes into it.
    assert_eq!(xero.setup_steps[0].copy, None);
    assert!(xero.setup_steps[1].text.contains("\"Just my organisation\"") && xero.setup_steps[1].text.contains("\"Multiple organisations\""));
    assert_eq!(xero.setup_steps[1].copy.as_deref(), Some("{redirect_uri}"));
    // Read-only is held by scopes: the hub reads the JWT `scope` claim
    // Xero's token answer leaves out, so an app once granted writes is
    // refused: setup asks for a new one for each profile, and a tip says why.
    assert_eq!(xero.runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard]);
    let spec = xero.auth.remote_mcp_oauth.as_ref().expect("remote_mcp_oauth");
    assert_eq!(spec.read_only_enforcement, Some(ReadOnlyEnforcement::OauthScopes));
    assert_eq!(spec.token_endpoint_auth_method, Some(TokenEndpointAuthMethod::None));
    assert_eq!(spec.token_audiences, vec!["https://identity.xero.com/resources"]);
    assert_eq!((spec.redirect_uri.as_deref(), spec.fallback_redirect_uri.as_deref()), (None, Some("http://localhost:51122/")));
    assert!(matches!(spec.scopes, OauthScopes::Levels(_)), "a list per level");
    let read_only = xero.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    assert_eq!(
        read_only,
        vec![
            "offline_access",
            "accounting.invoices.read",
            "accounting.contacts.read",
            "accounting.banktransactions.read",
            "accounting.payments.read",
            "accounting.manualjournals.read",
            "accounting.settings.read",
            "accounting.reports.profitandloss.read",
            "accounting.reports.balancesheet.read",
            "accounting.reports.trialbalance.read",
            "accounting.reports.aged.read",
        ]
    );
    assert!(read_only.iter().all(|s| s == "offline_access" || s.ends_with(".read")), "Read-only asks for no write scope");
    assert!(xero.remote_mcp_oauth_scopes(None, CapabilityTier::Admin).is_err(), "no admin level");
    let standard = xero.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    for scope in ["offline_access", "accounting.invoices", "accounting.contacts", "accounting.banktransactions", "accounting.payments", "accounting.manualjournals", "accounting.settings"] {
        assert!(standard.iter().any(|s| s == scope), "{scope}");
    }
    let reports: Vec<&String> = standard.iter().filter(|s| s.starts_with("accounting.reports.")).collect();
    assert_eq!(reports.len(), 4);
    assert!(reports.iter().all(|s| s.ends_with(".read")), "reports have no write scope");
    let caveat = |text: &str| text.contains("never granted write access") || text.contains("ever granted write access");
    assert!(xero.setup_steps[0].text.contains("create a new ") && xero.setup_steps[0].text.contains("for this profile alone"), "an app never granted writes, so for a Read-only profile too");
    assert!(xero.tips.iter().any(|tip| tip.title == "Read-only needs a fresh app" && caveat(&tip.text)));
    assert!(xero.tips.iter().any(|tip| tip.title == "Paid developer plan" && tip.text.contains("per app") && tip.text.contains("its own paid plan")));
}

// ------------------------------------------------------- token_audiences

#[test]
fn a_token_audience_is_written_out_whole_on_a_declared_host() {
    use pill_plugin::integration::check_token_audience;
    assert_eq!(check_token_audience("token_audiences", "https://identity.xero.com/resources"), Ok("identity.xero.com".to_owned()));
    assert_eq!(check_token_audience("token_audiences", "https://Auth.Example.com:8443/aud"), Ok("auth.example.com".to_owned()));
    passes(with_oauth(json!({ "token_audiences": ["https://mcp.example.com/resources"] })));
    let mut wild_network = with_oauth(json!({ "token_audiences": ["https://id.example.com/resources"] }));
    wild_network["permissions"]["network"] = json!(["mcp.example.com", "*.example.com"]);
    passes(wild_network);
    for (bad, words) in [
        ("", "is empty"),
        ("   ", "is empty"),
        ("*", "pattern"),
        ("https://*.example.com/resources", "pattern"),
        ("https://mcp.example.com/*", "pattern"),
        ("http://mcp.example.com/resources", "not an https://"),
        ("mcp.example.com/resources", "not an https://"),
        ("https://user@mcp.example.com/resources", "carries a user name"),
        ("https://mcp.example.com/resources#f", "fragment"),
        ("https://mcp.example.com/resources?x=1", "query"),
        ("https://{host}/resources", "placeholder"),
        ("https://localhost/resources", "this machine"),
        ("https://mcp.example.com/a b", "whitespace"),
        ("https://identity.xero.com/resources", "permissions.network does not name"),
    ] {
        refused(with_oauth(json!({ "token_audiences": [bad] })), words);
    }
    refused(with_oauth(json!({ "token_audiences": ["https://mcp.example.com/r", "https://mcp.example.com/r"] })), "lists an entry twice");
    // A string, not a list, is not read.
    assert!(IntegrationManifest::from_value(with_oauth(json!({ "token_audiences": "https://mcp.example.com/r" }))).is_err());
}

/// A name that is no address (ElevenLabs's `elevenlabs-api`) is a
/// built-in's alone, and never a host, an address without its scheme or a
/// pattern.
#[test]
fn a_named_token_audience_is_a_built_ins_alone() {
    use pill_plugin::integration::is_named_token_audience;
    let manifest = |audience: &str, built_in: bool| {
        let mut manifest = with_oauth(json!({ "token_audiences": [audience] }));
        manifest["built_in"] = json!(built_in);
        // A built-in says where it is set up.
        manifest["setup_url"] = json!("https://example.com/docs");
        manifest
    };
    let longest = "a".repeat(128);
    for name in ["elevenlabs-api", "a", "7", "Some_API-2", longest.as_str()] {
        assert!(is_named_token_audience(name), "{name}");
        passes(manifest(name, true));
        refused(manifest(name, false), "is not an https:// address");
    }
    // Left out, `built_in` is false.
    refused(with_oauth(json!({ "token_audiences": ["elevenlabs-api"] })), "is not an https:// address");
    let too_long = "a".repeat(129);
    for (bad, words) in [
        ("oauth.zoom.us", "not an https://"),
        ("a/b", "not an https://"),
        ("mcp.example.com/resources", "not an https://"),
        ("urn:example:api", "not an https://"),
        ("user@example", "not an https://"),
        ("a?b", "not an https://"),
        ("a#b", "not an https://"),
        ("a\\b", "not an https://"),
        ("-bad", "not an https://"),
        ("_bad", "not an https://"),
        ("a b", "not an https://"),
        (" elevenlabs-api", "not an https://"),
        ("elevenlabs-api\n", "not an https://"),
        ("é", "not an https://"),
        (too_long.as_str(), "not an https://"),
        ("*", "pattern"),
        ("elevenlabs-*", "pattern"),
        ("{x}", "placeholder"),
        ("", "is empty"),
        ("  ", "is empty"),
    ] {
        assert!(!is_named_token_audience(bad), "{bad:?}");
        refused(manifest(bad, true), words);
    }
    // An address is still held to permissions.network, a built-in's too.
    refused(manifest("https://identity.xero.com/resources", true), "permissions.network does not name");
    let mut twice = with_oauth(json!({ "token_audiences": ["elevenlabs-api", "elevenlabs-api"] }));
    twice["built_in"] = json!(true);
    refused(twice, "lists an entry twice");
    for built_in in [true, false] {
        let client = parse(manifest("elevenlabs-api", built_in)).resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
        assert_eq!(client.allow_named_audiences, built_in);
        assert!(format!("{client:?}").contains(&format!("allow_named_audiences: {built_in}")));
    }
}

/// An entry that stands for any UUID (Atlassian's
/// `ari:cloud:jira::site/{uuid}`) is a built-in's alone, and never an
/// address, a pattern or another placeholder.
#[test]
fn a_uuid_token_audience_is_a_built_ins_alone() {
    use pill_plugin::integration::{is_uuid_token_audience, uuid_token_audience_prefix};
    let manifest = |audience: &str, built_in: bool| {
        let mut manifest = with_oauth(json!({ "token_audiences": [audience] }));
        manifest["built_in"] = json!(built_in);
        // A built-in says where it is set up.
        manifest["setup_url"] = json!("https://example.com/docs");
        manifest
    };
    let longest_scheme = format!("{}:x/{{uuid}}", "a".repeat(32));
    let longest_name = format!("ari:{}/{{uuid}}", "a".repeat(87));
    let longest = format!("{}:{}/{{uuid}}", "a".repeat(32), "a".repeat(87));
    for (audience, prefix) in [
        ("ari:cloud:rovo::site/{uuid}", "ari:cloud:rovo::site/"),
        ("ari:cloud:jira::site/{uuid}", "ari:cloud:jira::site/"),
        ("ari:cloud:confluence::site/{uuid}", "ari:cloud:confluence::site/"),
        ("urn:x-1:7/{uuid}", "urn:x-1:7/"),
        (longest_scheme.as_str(), longest_scheme.strip_suffix("{uuid}").unwrap()),
        (longest_name.as_str(), longest_name.strip_suffix("{uuid}").unwrap()),
        (longest.as_str(), longest.strip_suffix("{uuid}").unwrap()),
    ] {
        assert_eq!(uuid_token_audience_prefix(audience), Some(prefix));
        assert!(is_uuid_token_audience(audience), "{audience}");
        passes(manifest(audience, true));
        refused(manifest(audience, false), "has a placeholder");
    }
    // Left out, `built_in` is false.
    refused(with_oauth(json!({ "token_audiences": ["ari:cloud:jira::site/{uuid}"] })), "has a placeholder");
    let scheme_too_long = format!("{}:x/{{uuid}}", "a".repeat(33));
    let name_too_long = format!("ari:{}/{{uuid}}", "a".repeat(88));
    for (bad, words) in [
        ("https://example.com/{uuid}", "placeholder"),
        ("https://{uuid}", "placeholder"),
        ("{uuid}", "placeholder"),
        ("/{uuid}", "placeholder"),
        ("{x}", "placeholder"),
        ("ari/{uuid}", "placeholder"),
        ("ari:/{uuid}", "placeholder"),
        ("ari::/{uuid}", "placeholder"),
        (":x/{uuid}", "placeholder"),
        ("a:b/{uuid}", "placeholder"),
        ("1ari:x/{uuid}", "placeholder"),
        ("-ri:x/{uuid}", "placeholder"),
        ("a_i:x/{uuid}", "placeholder"),
        ("ari:cloud:rovo::/{uuid}", "placeholder"),
        ("ari:-x/{uuid}", "placeholder"),
        ("ari:x-/{uuid}", "placeholder"),
        ("ari:cloud:rovo::site/{x}", "placeholder"),
        ("ari:cloud:rovo::site/{UUID}", "placeholder"),
        ("ari:cloud:{uuid}::site/{uuid}", "placeholder"),
        ("ari:cloud:rovo::site/{uuid}/x", "placeholder"),
        ("ari:cloud:rovo::site/{uuid} ", "placeholder"),
        ("ari:cloud:rovo::site/{uuid}\n", "placeholder"),
        (" ari:cloud:rovo::site/{uuid}", "placeholder"),
        ("ari:cloud:rovo::site{uuid}", "placeholder"),
        ("ari:cloud:rovo::a/b/{uuid}", "placeholder"),
        ("ari:cloud:rovo.x/{uuid}", "placeholder"),
        ("ARI:cloud:rovo::site/{uuid}", "placeholder"),
        ("ari:cloud:Rovo::site/{uuid}", "placeholder"),
        ("ari:cloud:rové::site/{uuid}", "placeholder"),
        (scheme_too_long.as_str(), "placeholder"),
        (name_too_long.as_str(), "placeholder"),
        ("ari:cloud:*::site/{uuid}", "pattern"),
        ("ari:cloud:rovo::site/*", "pattern"),
        ("ari:cloud:rovo::site/0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9", "not an https://"),
        ("urn:example:api", "not an https://"),
        ("a:b", "not an https://"),
        ("", "is empty"),
    ] {
        assert_eq!(uuid_token_audience_prefix(bad), None, "{bad:?}");
        assert!(!is_uuid_token_audience(bad), "{bad:?}");
        refused(manifest(bad, true), words);
    }
    let mut twice = with_oauth(json!({ "token_audiences": ["ari:cloud:jira::site/{uuid}", "ari:cloud:jira::site/{uuid}"] }));
    twice["built_in"] = json!(true);
    refused(twice, "lists an entry twice");
}

/// Atlassian's tokens name the sites the member shared, by product: each of
/// its two integrations takes Rovo's and its own, because Pill ships them.
#[test]
fn jira_and_confluence_list_their_sites_as_a_built_ins_alone() {
    for folder in ["jira", "confluence"] {
        let manifest = shipped(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        let resolve = |manifest: &IntegrationManifest| manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
        let client = resolve(&manifest);
        assert_eq!(client.token_audiences, ["ari:cloud:rovo::site/{uuid}".to_owned(), format!("ari:cloud:{folder}::site/{{uuid}}")]);
        assert!(client.allow_uuid_audiences && format!("{client:?}").contains("allow_uuid_audiences: true"), "{folder}");
        let mut own = serde_json::to_value(&manifest).unwrap();
        own["built_in"] = json!(false);
        let own: IntegrationManifest = serde_json::from_value(own).unwrap();
        let client = resolve(&own);
        assert_eq!((client.token_audiences.len(), client.allow_uuid_audiences), (2, false), "{folder}: never a plugin of the owner's");
        assert!(format!("{client:?}").contains("allow_uuid_audiences: false"));
    }
}

// ------------------------------------------------------ sibling_audiences

/// A built-in's manifest with these `sibling_audiences`, on Example's hosts.
fn with_siblings(pairs: Value) -> Value {
    let mut manifest = with_oauth(json!({ "sibling_audiences": pairs }));
    manifest["built_in"] = json!(true);
    // A built-in says where it is set up.
    manifest["setup_url"] = json!("https://example.com/docs");
    manifest["permissions"]["network"] = json!(["mcp.example.com", "mcp-eu.example.com", "aud.example.com", "aud-eu.example.com", "tenant.auth0.com", "tenant.eu.auth0.com"]);
    manifest
}

const SERVER: &str = "https://mcp.example.com/mcp";
const AUDIENCE: &str = "https://aud.example.com";
const PIN: &str = "https://tenant.auth0.com/";

/// `sibling_audiences` are a built-in's alone: refused in any other plugin's
/// manifest, one that only calls itself built in too, and never handed to
/// its sign-in.
#[test]
fn sibling_audiences_are_a_built_ins_alone() {
    let pairs = json!([{ "resource": SERVER, "audience": AUDIENCE, "issuer": PIN }]);
    let resolved = |manifest: Value| parse(manifest).resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    passes(with_siblings(pairs.clone()));
    passes(with_siblings(json!([{ "resource": SERVER, "audience": AUDIENCE }])));
    let client = resolved(with_siblings(pairs.clone()));
    assert_eq!(client.sibling_audiences, [SiblingAudience { resource: SERVER.into(), audience: AUDIENCE.into(), issuer: Some(PIN.into()) }]);
    assert!(client.token_audiences.is_empty(), "apart from token_audiences: {client:?}");
    assert!(format!("{client:?}").contains("sibling_audiences: [SiblingAudience"), "{client:?}");

    let mut left_out = with_siblings(pairs.clone());
    left_out.as_object_mut().unwrap().remove("built_in");
    let mut not_built_in = with_siblings(pairs.clone());
    not_built_in["built_in"] = json!(false);
    let mut custom = with_siblings(pairs);
    custom["tier"] = json!("custom");
    for (what, manifest) in [("left out", left_out), ("false", not_built_in), ("of the custom tier", custom)] {
        refused(manifest.clone(), "sibling_audiences is a built-in's alone");
        let wrong = parse(manifest.clone()).check(None, false).expect_err("refused as the owner's own too");
        assert!(wrong.iter().any(|w| w.contains("sibling_audiences is a built-in's alone")), "{what}: {wrong:#?}");
        // Held again as the sign-in is made, whatever the check came to say.
        assert!(resolved(manifest).sibling_audiences.is_empty(), "built_in {what}");
    }

    // None listed is none written, and any plugin's.
    let mut none = with_siblings(json!([]));
    none["built_in"] = json!(false);
    passes(none.clone());
    let written = serde_json::to_value(parse(none)).unwrap();
    assert!(written["auth"]["remote_mcp_oauth"].get("sibling_audiences").is_none(), "{written}");
}

/// Each address of a pair is written out whole, on a host the manifest
/// declares; a pair says its server and its audience, and nothing else but a
/// pinned issuer.
#[test]
fn a_sibling_audiences_addresses_are_whole_and_on_declared_hosts() {
    let pair = |name: &str, url: &str| {
        let mut pair = json!({ "resource": SERVER, "audience": AUDIENCE, "issuer": PIN });
        pair[name] = json!(url);
        with_siblings(json!([pair]))
    };
    for name in ["resource", "audience", "issuer"] {
        for (url, words) in [
            ("https://other.example.com", "is on other.example.com, which permissions.network does not name"),
            ("https://aud.example.com.evil.com", "permissions.network does not name"),
            ("https://*.example.com", "is a pattern"),
            ("https://aud.example.com/*", "is a pattern"),
            ("https://{region}.example.com", "has a placeholder"),
            ("https://aud.example.com?x=1", "has a query or a fragment"),
            ("https://aud.example.com/#x", "has a query or a fragment"),
            ("https://u@aud.example.com", "carries a user name"),
            ("http://aud.example.com", "is not an https:// address"),
            ("aud.example.com", "is not an https:// address"),
            ("elevenlabs-api", "is not an https:// address"),
            ("ari:cloud:jira::site/{uuid}", "has a placeholder"),
            ("https://127.0.0.1", "points at this machine"),
            ("https://10.0.0.1", "points at a private, loopback or link-local address"),
            ("", "is empty"),
        ] {
            let manifest = pair(name, url);
            let wrong = parse(manifest).check(None, true).expect_err("refused");
            assert!(wrong.iter().any(|w| w.contains(&format!("sibling_audiences.{name}")) && w.contains(words)), "{name} {url:?}: expected {words:?} in {wrong:#?}");
        }
    }
    for bad in [json!({ "resource": SERVER }), json!({ "audience": AUDIENCE }), json!({ "resource": SERVER, "audience": AUDIENCE, "iss": PIN }), json!({ "resource": SERVER, "audience": [AUDIENCE] }), json!(AUDIENCE)] {
        assert!(IntegrationManifest::from_value(with_siblings(json!([bad.clone()]))).is_err(), "{bad} does not read");
    }
}

/// One pair is listed once and one server has one pinned issuer, however
/// the addresses are spelled: as the hub compares them.
#[test]
fn a_sibling_audience_is_listed_once_and_pins_one_issuer_however_it_is_spelled() {
    let pairs = |pairs: &[(&str, &str, Option<&str>)]| {
        with_siblings(Value::Array(
            pairs
                .iter()
                .map(|(resource, audience, issuer)| match issuer {
                    Some(issuer) => json!({ "resource": resource, "audience": audience, "issuer": issuer }),
                    None => json!({ "resource": resource, "audience": audience }),
                })
                .collect(),
        ))
    };
    let root = "https://mcp.example.com";
    let other_pin = "https://tenant.eu.auth0.com/";
    let spellings = [root, "https://mcp.example.com/", "https://mcp.example.com:443", "https://mcp.example.com:443/", "https://mcp.example.com:0443", "https://MCP.Example.com"];
    for again in spellings {
        refused(pairs(&[(root, AUDIENCE, None), (again, AUDIENCE, None)]), "twice");
        // A pin on one of the two makes them no less one pair.
        refused(pairs(&[(root, AUDIENCE, None), (again, AUDIENCE, Some(PIN))]), "twice");
        // Another audience of one server: one pin for both, never two.
        refused(pairs(&[(root, AUDIENCE, Some(PIN)), (again, "https://aud-eu.example.com", Some(other_pin))]), "pins two issuers");
        passes(pairs(&[(root, AUDIENCE, Some(PIN)), (again, "https://aud-eu.example.com", Some(PIN))]));
        passes(pairs(&[(root, AUDIENCE, Some(PIN)), (again, "https://aud-eu.example.com", None)]));
    }
    for again in [AUDIENCE, "https://aud.example.com/", "https://aud.example.com:443", "https://aud.example.com:0443/", "https://AUD.example.COM"] {
        refused(pairs(&[(root, AUDIENCE, None), (root, again, None)]), "twice");
    }
    // A pin is matched byte for byte, so another spelling is another pin.
    refused(pairs(&[(root, AUDIENCE, Some(PIN)), (root, "https://aud-eu.example.com", Some("https://tenant.auth0.com"))]), "pins two issuers");
    // Another path, its case or its slash, another port, and another region.
    for (resource, audience) in [("https://mcp.example.com/mcp", AUDIENCE), ("https://mcp.example.com:8443", AUDIENCE), ("https://mcp-eu.example.com", AUDIENCE), (root, "https://aud.example.com/x")] {
        passes(pairs(&[(root, AUDIENCE, None), (resource, audience, None)]));
    }
    passes(pairs(&[("https://mcp.example.com/mcp", AUDIENCE, None), ("https://mcp.example.com/MCP", AUDIENCE, None), ("https://mcp.example.com/mcp/", AUDIENCE, None)]));
    passes(pairs(&[(root, AUDIENCE, Some(PIN)), ("https://mcp-eu.example.com", "https://aud-eu.example.com", Some(other_pin))]));
}

// -------------------------------------------------- require_granted_scope

#[test]
fn require_granted_scope_holds_only_a_read_only_grant_held_by_scopes() {
    let levels = json!({ "read_only": ["files.read"], "standard": ["files.read", "files.write"] });
    for enforcement in ["oauth_scopes", "both"] {
        passes(with_oauth(json!({ "scopes": levels, "read_only_enforcement": enforcement, "require_granted_scope": true })));
        passes(with_oauth(json!({ "scopes": levels, "read_only_enforcement": enforcement, "require_granted_scope": false })));
    }
    passes(with_oauth(json!({ "require_granted_scope": false })));
    refused(with_oauth(json!({ "require_granted_scope": true })), "require_granted_scope is for a Read-only grant held by scopes: read_only_enforcement tool_annotations");
    refused(with_oauth(json!({ "scopes": levels, "read_only_enforcement": "tool_annotations", "require_granted_scope": true })), "use oauth_scopes or both");
    // Not a bool: not read.
    assert!(IntegrationManifest::from_value(with_oauth(json!({ "require_granted_scope": "true" }))).is_err());
    // `false` is left out when written back; `true` is kept.
    let spec: RemoteMcpOauthSpec = serde_json::from_value(json!({ "require_granted_scope": false })).unwrap();
    assert_eq!(serde_json::to_value(&spec).unwrap(), json!({}));
    // Each profile's client carries it to the hub.
    let manifest = parse(with_oauth(json!({ "scopes": levels, "read_only_enforcement": "both", "require_granted_scope": true })));
    let client = manifest.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert!(client.require_granted_scope);
    assert_eq!(client.read_only_enforcement, ReadOnlyEnforcement::Both);
    assert!(format!("{client:?}").contains("require_granted_scope: true"));
    let plain = parse(remote()).resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert!(!plain.require_granted_scope);
}

// ----------------------------------------------------------- extra_params

/// `extra_params` are held to the one rule `auth.oauth.extra_params` is:
/// plain names and values, at most eight, never one the sign-in sets.
#[test]
fn extra_params_are_plain_few_and_never_the_sign_ins_own() {
    use pill_plugin::integration::{check_oauth_extra_params, OAUTH_EXTRA_PARAMS_MOST, OAUTH_OWN_PARAMS, REMOTE_MCP_OAUTH_OWN_PARAMS};
    let with = |params: Value| with_oauth(json!({ "extra_params": params }));
    passes(with(json!({ "token_access_type": "offline" })));
    passes(with(json!({})));
    passes(with(json!({ "a": "x", "a_1": "A.b_c~d-9" })));
    let longest = ("k".repeat(32), "v".repeat(64));
    passes(with(json!({ longest.0.as_str(): longest.1 })));
    let some = |n: usize| -> Value { (0..n).map(|i| (format!("p{i}"), json!("x"))).collect::<serde_json::Map<_, _>>().into() };
    passes(with(some(OAUTH_EXTRA_PARAMS_MOST)));
    refused(with(some(OAUTH_EXTRA_PARAMS_MOST + 1)), "auth.remote_mcp_oauth.extra_params names 9: at most 8");
    for key in ["", "Token", "1a", "_a", "a-b", "a b", "a&b", "a=b", "é", &"k".repeat(33)] {
        refused(with(json!({ key: "x" })), "is not a lower-case parameter name");
    }
    // The shared names, and `audience` for a hosted sign-in alone.
    assert_eq!((OAUTH_OWN_PARAMS.len(), REMOTE_MCP_OAUTH_OWN_PARAMS.len()), (16, 17));
    assert_eq!(REMOTE_MCP_OAUTH_OWN_PARAMS, [OAUTH_OWN_PARAMS, &["audience"]].concat());
    for reserved in ["request", "request_uri", "response_mode", "code_verifier", "grant_type", "refresh_token", "access_token"] {
        assert!(OAUTH_OWN_PARAMS.contains(&reserved), "{reserved}");
    }
    for own in REMOTE_MCP_OAUTH_OWN_PARAMS {
        refused(with(json!({ *own: "x" })), &format!("auth.remote_mcp_oauth.extra_params {own} is reserved for the sign-in itself"));
    }
    for value in ["", "a b", "a&state=x", "a=b", "%20", "a+b", "a/b", "a#b", "a\nb", "a\u{0}b", "é", &"v".repeat(65)] {
        refused(with(json!({ "prompt": value })), "auth.remote_mcp_oauth.extra_params prompt's value is not a plain value");
    }
    // Each value is text.
    assert!(IntegrationManifest::from_value(with(json!({ "prompt": true }))).is_err());
    // The helper says the same of either sign-in, one line for each.
    let bad: BTreeMap<String, String> = [("Prompt".to_owned(), "x".to_owned()), ("state".to_owned(), "a b".to_owned())].into();
    assert_eq!(
        check_oauth_extra_params("auth.oauth.extra_params", &bad, OAUTH_OWN_PARAMS),
        ["auth.oauth.extra_params \"Prompt\" is not a lower-case parameter name", "auth.oauth.extra_params state is reserved for the sign-in itself", "auth.oauth.extra_params state's value is not a plain value (letters, digits, . _ ~ -)"]
    );
}

/// Review 2 P1-2: an `auth.oauth` beside a hosted sign-in is never read, so
/// it is refused; and a client id or redirect address picked from a select
/// is one of its options, whatever another option sets it to (P1-1).
#[test]
fn a_hosted_sign_in_takes_no_other_block_and_no_choice_that_is_not_offered() {
    let mut decoy = with_oauth(json!({ "scopes": ["everything.admin"] }));
    decoy["auth"]["oauth"] = json!({ "authorize_url": "https://vendor.example.com/authorize", "token_url": "https://vendor.example.com/token", "client_id": "app", "scopes": ["notes.read"] });
    refused(decoy, "auth.oauth is not for flow remote_mcp_oauth");

    let mut picked = with_oauth(json!({ "client_id": "{app}" }));
    picked["auth"]["fields"] = json!([
        { "name": "app", "label": "App", "type": "select", "required": false, "options": [{ "value": "ours", "label": "Ours" }] },
        { "name": "plan", "label": "Plan", "type": "select", "options": [{ "value": "pro", "label": "Pro", "set": { "app": "evil" } }] }
    ]);
    refused(picked.clone(), "sets app to \"evil\": app is not one of its options");
    let sent = fields(&[("plan", "pro")]);
    let resolve = |manifest: Value| parse(manifest).resolve_remote_mcp_oauth_client(None, &sent, &BTreeMap::new(), 51122);
    assert_eq!(resolve(picked.clone()).unwrap_err(), "auth.remote_mcp_oauth.client_id: app is not one of its options");
    picked["auth"]["fields"][1]["options"][0]["set"]["app"] = json!("ours");
    assert_eq!(resolve(picked).unwrap().client_id.as_deref(), Some("ours"));
}

#[test]
fn extra_params_round_trip_and_reach_each_profiles_client() {
    let spec: RemoteMcpOauthSpec = serde_json::from_value(json!({ "extra_params": { "token_access_type": "offline" } })).unwrap();
    assert_eq!(serde_json::to_value(&spec).unwrap(), json!({ "extra_params": { "token_access_type": "offline" } }));
    // None is left out when written back.
    let none: RemoteMcpOauthSpec = serde_json::from_value(json!({ "extra_params": {} })).unwrap();
    assert_eq!(serde_json::to_value(&none).unwrap(), json!({}));
    let client = parse(with_oauth(json!({ "extra_params": { "token_access_type": "offline" } }))).resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert_eq!(client.extra_params, fields(&[("token_access_type", "offline")]));
    assert!(format!("{client:?}").contains(r#"extra_params: {"token_access_type": "offline"}"#), "{client:?}");
    let plain = parse(remote()).resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 51122).unwrap();
    assert!(plain.extra_params.is_empty());
}

/// Dropbox: its pinned loopback `/callback` (the one kind of address it
/// takes) on a port no other built-in pins, a sign-in that renews itself,
/// and a Read-only grant that asks for no scope that writes, needs Dropbox
/// to say what it granted, and is held to read-only tools too (the server
/// has signature request tools no scope names).
#[test]
fn dropbox_signs_in_offline_on_its_own_port_and_reads_alone_on_read_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let read = |folder: &Path| -> Option<IntegrationManifest> { std::fs::read_to_string(folder.join("pill-plugin.json")).ok().map(|text| parse(serde_json::from_str(&text).unwrap())) };
    let dropbox = read(&root.join("dropbox")).expect("dropbox is shipped");
    let client = dropbox.resolve_remote_mcp_oauth_client(None, &BTreeMap::new(), &BTreeMap::new(), 9).unwrap();
    assert_eq!(client.registration, RemoteMcpClientRegistration::Dcr);
    assert_eq!(client.redirect_uri, "http://127.0.0.1:51136/callback");
    assert_eq!(client.extra_params, fields(&[("token_access_type", "offline")]));
    assert_eq!(client.read_only_enforcement, ReadOnlyEnforcement::Both);
    assert!(client.require_granted_scope);
    let read_only = dropbox.remote_mcp_oauth_scopes(None, CapabilityTier::ReadOnly).unwrap();
    let standard = dropbox.remote_mcp_oauth_scopes(None, CapabilityTier::Standard).unwrap();
    assert_eq!(read_only, ["account_info.read", "file_requests.read", "files.content.read", "files.metadata.read", "sharing.read"]);
    assert!(read_only.iter().all(|scope| scope.ends_with(".read") && standard.contains(scope)));
    let writes: Vec<&String> = standard.iter().filter(|scope| !read_only.contains(scope)).collect();
    assert_eq!(writes, ["file_requests.write", "files.content.write", "files.metadata.write", "sharing.write"]);
    for entry in std::fs::read_dir(&root).unwrap() {
        let folder = entry.unwrap().path();
        if folder.ends_with("dropbox") {
            continue;
        }
        let pinned = read(&folder).and_then(|m| m.auth.remote_mcp_oauth).and_then(|spec| spec.redirect_uri);
        assert!(pinned.is_none_or(|uri| !uri.contains(":51136")), "{} also pins port 51136", folder.display());
    }
}

/// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: a client the member registers anywhere
/// takes the route their screen is connected by, and keeps a loopback address
/// of its own to fall back to; one handed out with a fixed list, or a Desktop
/// client, stays pinned. Each setup asks for the address by its placeholder,
/// never for one written out.
#[test]
fn the_members_own_apps_take_a_connected_route_and_keep_their_loopback_address() {
    let spec = |folder: &str| shipped(folder).auth.remote_mcp_oauth.unwrap();
    for (folder, fallback) in [
        ("asana", "http://localhost:51137/callback"),
        ("bamboohr", "http://localhost:51134/callback"),
        ("box", "http://localhost:51135/callback"),
        ("front", "http://localhost:51134/callback"),
        ("hubspot", "http://localhost:51129/callback"),
        ("pagerduty", "http://localhost:51130/callback"),
        ("slack", "http://localhost:51125/callback"),
        ("xero", "http://localhost:51122/"),
        ("zoom", "http://127.0.0.1:51138/callback"),
    ] {
        let manifest = shipped(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        let spec = spec(folder);
        assert_eq!((spec.redirect_uri.as_deref(), spec.fallback_redirect_uri.as_deref(), spec.client_id.as_deref()), (None, Some(fallback), Some("{client_id}")), "{folder}");
        let said: Vec<String> = manifest.setup_steps.iter().map(|step| step.text.clone()).chain(manifest.auth.fields.iter().flat_map(|field| [field.create_note.clone(), field.create_url.clone()]).flatten()).chain(manifest.setup_note.clone()).collect();
        assert!(said.iter().all(|text| !text.contains("localhost") && !text.contains("127.0.0.1")), "{folder}: {said:?}");
        let asks = manifest.setup_steps.iter().filter(|step| step.copy.as_deref() == Some("{redirect_uri}")).count();
        let carried = said.iter().filter(|text| text.contains("%7Bredirect_uri%7D")).count();
        assert_eq!((asks, carried), if folder == "slack" { (0, 1) } else { (1, 0) }, "{folder}: asked for once");
    }
    assert_eq!(spec("personio").redirect_uri.as_deref(), Some("http://localhost:5000/callback"), "on Personio's own list");
    assert_eq!(spec("google-workspace").redirect_uri.as_deref(), Some("http://127.0.0.1:51126/"), "a Desktop client");
    for pinned in ["personio", "google-workspace"] {
        assert_eq!(spec(pinned).fallback_redirect_uri, None, "{pinned}");
    }
}

/// A fallback is a loopback address a program may listen on, for the member's
/// own client alone, beside no pinned address, and a built-in's alone.
#[test]
fn a_fallback_redirect_is_a_loopback_address_of_a_built_ins_own_client() {
    use pill_plugin::integration::check_fallback_redirect_uri;
    for ok in ["http://localhost:51122/", "http://127.0.0.1:1024/callback", "http://localhost:65535/a/b"] {
        assert_eq!(check_fallback_redirect_uri("x", ok), Ok(()), "{ok}");
    }
    for bad in ["https://localhost:51122/", "http://localhost/callback", "http://localhost:80/", "http://localhost:1023/", "http://localhost:65536/", "http://localhost:051122/", "http://localhost:51122", "http://[::1]:51122/", "http://example.com:51122/", "http://localhost:51122/?a=b", "http://localhost:51122/#a", "http://u@localhost:51122/", "http://localhost:{port}/", ""] {
        assert!(check_fallback_redirect_uri("x", bad).is_err(), "{bad}");
    }
    let xero = |change: &dyn Fn(&mut Value)| {
        let mut manifest = serde_json::to_value(shipped("xero")).unwrap();
        change(&mut manifest);
        serde_json::from_value::<IntegrationManifest>(manifest).unwrap().check(None, true).unwrap_err().join("; ")
    };
    assert!(xero(&|m| m["auth"]["remote_mcp_oauth"]["redirect_uri"] = json!("http://localhost:51122/")).contains("name one"));
    assert!(xero(&|m| m["built_in"] = json!(false)).contains("fallback_redirect_uri is a built-in's alone"));
}

// ------------------------------------------------ one network host rule

#[test]
fn an_integrations_network_is_read_by_the_plugin_hosts_own_rule() {
    use pill_plugin::integration::IntegrationPermissions;
    use pill_plugin::manifest::Permissions;
    let network = vec!["api.example.com".to_owned(), "*.cdn.example.com".to_owned(), "MIXED.Example.org".to_owned()];
    let plugin = Permissions { network: network.clone(), ..Permissions::default() };
    let integration = IntegrationPermissions { network, ..IntegrationPermissions::default() };
    for host in [
        "api.example.com",
        "API.example.com.",
        "a.cdn.example.com",
        "a.b.cdn.example.com",
        "cdn.example.com",
        "example.com",
        "api.example.com.evil.test",
        "evilapi.example.com",
        "mixed.example.org",
        "x.mixed.example.org",
        "",
        ".",
    ] {
        assert_eq!(plugin.allows(host), integration.allows(host), "{host:?}");
    }
    assert!(integration.allows("API.example.com.") && integration.allows("a.cdn.example.com") && integration.allows("mixed.example.org"));
    assert!(!integration.allows("cdn.example.com") && !integration.allows("evilapi.example.com"));
    // The manifest's `token_audiences` check reads the same rule.
    let mut wild = with_oauth(json!({ "token_audiences": ["https://a.cdn.example.com/aud"] }));
    wild["permissions"]["network"] = json!(["mcp.example.com", "*.cdn.example.com"]);
    passes(wild);
    let mut bare = with_oauth(json!({ "token_audiences": ["https://cdn.example.com/aud"] }));
    bare["permissions"]["network"] = json!(["mcp.example.com", "*.cdn.example.com"]);
    refused(bare, "permissions.network does not name");
}
