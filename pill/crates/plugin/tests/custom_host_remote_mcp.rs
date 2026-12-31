//! A hosted MCP server that is the member's own
//! (`auth.remote_mcp_api_key.allow_custom_host`): opt-in, one server, a
//! key, its address typed into a required `url` or `host` field right after
//! `https://`, and every address held to public HTTPS with a plain path,
//! when the manifest is read, when a profile is saved and when the hub
//! calls it. Splunk's shipped manifest uses it.
//!
//! Run with `cargo test -p pill-plugin --test custom_host_remote_mcp`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{check_custom_remote_mcp_url, normalize_custom_host_url, ApiKeyReadOnlyEnforcement, IntegrationManifest};
use serde_json::{json, Value};

/// A key-signed hosted server whose address is the member's own.
fn custom(url: &str, fields: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.own-server",
        "name": "Own Server",
        "version": "0.1.0",
        "kind": "integration",
        "publisher": "Your name",
        "icon": "icon.svg",
        "summary": "A server you run",
        "category": "software_cloud",
        "tier": "official_remote_mcp",
        "license": "LicenseRef-Proprietary-Remote-MCP",
        "runtime": {
            "mode": "remote_mcp",
            "remote_mcp_url": url,
            "os_support": ["macos", "linux", "windows"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": true, "isolation": "keychain_namespace" },
        "auth": {
            "flow": "api_key_guided",
            "fields": fields,
            "secrets": [{ "name": "token", "env": "OWN_SERVER_TOKEN", "label": "Token" }],
            "test_mcp_tool": { "name": "get_info", "arguments": {} },
            "remote_mcp_api_key": { "allow_custom_host": true, "read_only_enforcement": "tool_annotations" }
        },
        "agent_hints": { "summary_line": "Own Server: read and write things.", "safety_notes": ["Runs on the member's own server."] }
    })
}

fn endpoint() -> Value {
    json!([{ "name": "endpoint", "label": "Server URL", "type": "url" }])
}

fn host_port() -> Value {
    json!([{ "name": "host", "label": "Server", "type": "host", "port": { "name": "port", "default": 8089 } }])
}

fn parse(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("reads")
}

fn passes(value: Value) {
    assert_eq!(parse(value).check(None, true), Ok(()));
}

fn refused(value: Value, words: &str) {
    let wrong = parse(value).check(None, true).expect_err("refused");
    assert!(wrong.iter().any(|w| w.contains(words)), "expected {words:?} in {wrong:#?}");
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "browser-use-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud/pill-plugin.json"),
        "splunk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/splunk/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn shipped(folder: &str) -> IntegrationManifest {
    let path = manifest_of(folder);
    IntegrationManifest::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

// --------------------------------------------------------- the three shapes

#[test]
fn a_full_https_endpoint_is_typed_whole() {
    let manifest = parse(custom("https://{endpoint}", endpoint()));
    assert_eq!(manifest.check(None, true), Ok(()));
    assert!(manifest.custom_host());
    let url = |value: &str| manifest.remote_mcp_url(None, &fields(&[("endpoint", value)]));
    assert_eq!(url("https://mcp.example.com/services/mcp").unwrap(), "https://mcp.example.com/services/mcp");
    // `https://` may be left out, written in any case, or end in `/`:
    // never `https://https://` or `//`.
    assert_eq!(url("mcp.example.com/services/mcp").unwrap(), "https://mcp.example.com/services/mcp");
    assert_eq!(url("HTTPS://mcp.example.com/services/mcp/").unwrap(), "https://mcp.example.com/services/mcp");
    assert_eq!(url("  mcp.example.com:8089/services/mcp  ").unwrap(), "https://mcp.example.com:8089/services/mcp");
    assert!(url("").is_err(), "required");
    assert!(manifest.remote_mcp_url(None, &BTreeMap::new()).is_err(), "nothing given");
}

#[test]
fn a_base_url_takes_a_fixed_path() {
    let manifest = parse(custom("https://{server}/api/agent_builder/mcp", json!([{ "name": "server", "label": "Kibana URL", "type": "url" }])));
    assert_eq!(manifest.check(None, true), Ok(()));
    let url = |value: &str| manifest.remote_mcp_url(None, &fields(&[("server", value)]));
    assert_eq!(url("https://kibana.example.com").unwrap(), "https://kibana.example.com/api/agent_builder/mcp");
    assert_eq!(url("kibana.example.com/").unwrap(), "https://kibana.example.com/api/agent_builder/mcp", "no `//`");
    assert_eq!(url("https://example.com/s/team").unwrap(), "https://example.com/s/team/api/agent_builder/mcp");
}

#[test]
fn a_host_takes_its_own_port() {
    let manifest = parse(custom("https://{host}:{port}/services/mcp", host_port()));
    assert_eq!(manifest.check(None, true), Ok(()));
    let url = |pairs: &[(&str, &str)]| manifest.remote_mcp_url(None, &fields(pairs));
    assert_eq!(url(&[("host", "splunk.example.com")]).unwrap(), "https://splunk.example.com:8089/services/mcp", "the port's default");
    assert_eq!(url(&[("host", "splunk.example.com"), ("port", "443")]).unwrap(), "https://splunk.example.com:443/services/mcp");
    // Port stacking: a port in the host as well as the address's own.
    assert!(url(&[("host", "splunk.example.com:9999")]).unwrap_err().contains("gives its own"));
    assert!(url(&[("host", "splunk.example.com"), ("port", "0")]).is_err());
    assert!(url(&[("host", "splunk.example.com"), ("port", "70000")]).is_err());
    // A written port: the host may not add one either.
    let written = parse(custom("https://{host}:8089/services/mcp", json!([{ "name": "host", "label": "Server", "type": "host" }])));
    assert_eq!(written.check(None, true), Ok(()));
    assert_eq!(written.remote_mcp_url(None, &fields(&[("host", "splunk.example.com")])).unwrap(), "https://splunk.example.com:8089/services/mcp");
    assert!(written.remote_mcp_url(None, &fields(&[("host", "splunk.example.com:1")])).is_err());
    // No port in the address: the host may carry one.
    let bare = parse(custom("https://{host}/mcp", json!([{ "name": "host", "label": "Server", "type": "host" }])));
    assert_eq!(bare.check(None, true), Ok(()));
    assert_eq!(bare.remote_mcp_url(None, &fields(&[("host", "mcp.example.com:8443")])).unwrap(), "https://mcp.example.com:8443/mcp");
}

#[test]
fn a_select_may_still_fill_the_rest() {
    let mut value = custom("https://{host}/{locale}/mcp", json!([
        { "name": "host", "label": "Server", "type": "host" },
        { "name": "locale", "label": "Language", "type": "select", "default": "en-US", "options": [{ "value": "en-US", "label": "English" }, { "value": "de-DE", "label": "German" }] }
    ]));
    passes(value.clone());
    assert_eq!(parse(value.clone()).remote_mcp_url(None, &fields(&[("host", "a.example.com"), ("locale", "de-DE")])).unwrap(), "https://a.example.com/de-DE/mcp");
    value["auth"]["fields"][1]["options"][1]["value"] = json!("../x");
    refused(value, "plain DNS name piece");
}

// ------------------------------------------------------------ opt-in only

#[test]
fn without_the_flag_an_address_stays_pinned_by_selects() {
    let mut value = custom("https://{endpoint}", endpoint());
    value["auth"]["remote_mcp_api_key"]["allow_custom_host"] = json!(false);
    refused(value.clone(), "is not a select");
    value["auth"]["remote_mcp_api_key"].as_object_mut().unwrap().remove("allow_custom_host");
    refused(value, "is not a select");
    // Browser Use Cloud: a vendor's own server, never the member's.
    let browser_use = shipped("browser-use-cloud");
    assert!(!browser_use.custom_host());
    assert_eq!(browser_use.remote_mcp_api_key(None).unwrap().read_only_tools.map(|tools| tools.len()), Some(4));
}

#[test]
fn the_flag_is_only_for_one_server_signed_in_with_a_key() {
    // OAuth and no sign-in: the flag is a key's.
    for flow in ["remote_mcp_oauth", "none"] {
        let mut value = custom("https://{endpoint}", endpoint());
        value["auth"]["flow"] = json!(flow);
        value["auth"].as_object_mut().unwrap().remove("secrets");
        value["auth"].as_object_mut().unwrap().remove("test_mcp_tool");
        let wrong = parse(value).check(None, true).expect_err("refused");
        assert!(wrong.iter().any(|w| w.contains("remote_mcp_api_key")), "{flow}: {wrong:#?}");
    }
    // A bundle: one key is never sent to several servers.
    let mut bundle = custom("https://{endpoint}", endpoint());
    bundle["runtime"].as_object_mut().unwrap().remove("remote_mcp_url");
    bundle["runtime"]["remote_mcp_servers"] = json!([{ "id": "one", "url": "https://{endpoint}" }, { "id": "two", "url": "https://two.example.com/mcp" }]);
    refused(bundle, "never a bundle");
    // A dead flag: no field to type the server into.
    let dead = custom("https://mcp.example.com/mcp", json!([]));
    refused(dead, "names no url or host field");
    // Every way in says so.
    let mut two = custom("https://{endpoint}", endpoint());
    let way = two["auth"].clone();
    two["auth"] = json!({ "providers": [
        { "id": "key", "name": "Key", "flow": "api_key_guided", "fields": way["fields"], "secrets": way["secrets"], "test_mcp_tool": way["test_mcp_tool"], "remote_mcp_api_key": way["remote_mcp_api_key"] },
        { "id": "plain", "name": "Plain", "flow": "api_key_guided", "fields": way["fields"], "secrets": way["secrets"], "test_mcp_tool": way["test_mcp_tool"], "remote_mcp_api_key": { "read_only_enforcement": "tool_annotations" } }
    ] });
    refused(two, "every way in");
}

#[test]
fn only_a_required_url_or_host_field_names_the_server() {
    for (kind, words) in [("text", "a text field"), ("email", "an email field")] {
        refused(custom("https://{site}/mcp", json!([{ "name": "site", "label": "Site", "type": kind }])), if kind == "email" { "email" } else { words });
    }
    refused(custom("https://{endpoint}", json!([{ "name": "endpoint", "label": "Server URL", "type": "url", "required": false }])), "optional");
    refused(custom("https://{host}/mcp", json!([{ "name": "host", "label": "Server", "type": "host", "required": false }])), "optional");
    let mut secret = custom("https://{token}/mcp", json!([]));
    secret["auth"]["fields"] = json!([{ "name": "endpoint", "label": "Server URL", "type": "url" }]);
    refused(secret, "secret");
    refused(custom("https://{nowhere}/mcp", endpoint()), "does not ask for");
    // Two servers at once: one goes there alone.
    refused(custom("https://{endpoint}/{other}", json!([{ "name": "endpoint", "label": "A", "type": "url" }, { "name": "other", "label": "B", "type": "host" }])), "right after https://");
}

#[test]
fn the_server_goes_right_after_https_and_nowhere_else() {
    for url in ["https://mcp.{host}/mcp", "https://mcp.example.com/{host}", "https://mcp.example.com/mcp?h={host}", "https://x{host}/mcp", "https://{host}{host}/mcp"] {
        refused(custom(url, json!([{ "name": "host", "label": "Server", "type": "host" }])), "right after https://");
    }
    // A host made a subdomain of another: only its port or a path may follow.
    refused(custom("https://{host}.example.com/mcp", json!([{ "name": "host", "label": "Server", "type": "host" }])), "other than");
    // A url field followed by anything but a path.
    refused(custom("https://{endpoint}:8089/mcp", endpoint()), "other than");
    refused(custom("https://{endpoint}.example.com", endpoint()), "other than");
    // The port: its own host's, right after it, once.
    refused(custom("https://{host}/mcp/{port}", host_port()), "port");
    refused(custom("https://{host}:{port}:{port}/mcp", host_port()), "port");
}

#[test]
fn a_template_is_public_https_with_a_plain_path() {
    for (url, words) in [
        ("http://{endpoint}", "https://"),
        ("file://{endpoint}", "https://"),
        ("https://{endpoint}/mcp?x=1", "query"),
        ("https://{endpoint}/mcp#x", "query"),
        ("https://{endpoint}/a/../mcp", "a dot or an empty piece"),
        ("https://{endpoint}/a/./mcp", "a dot or an empty piece"),
        ("https://{endpoint}//mcp", "empty piece"),
        ("https://{endpoint}/%2e%2e/mcp", "hides"),
        ("https://{endpoint}/a%2Fb", "hides"),
        ("https://{endpoint}/a%5cb", "hides"),
        ("https://{endpoint}/a%25b", "hides"),
        ("https://{endpoint}/a b", "whitespace"),
        ("https://{endpoint}/a\\b", "backslash"),
    ] {
        refused(custom(url, endpoint()), words);
    }
}

// ------------------------------------------------------- what is typed in

#[test]
fn a_typed_address_is_held_to_public_https_with_a_plain_path() {
    let manifest = parse(custom("https://{endpoint}", endpoint()));
    let url = |value: &str| manifest.remote_mcp_url(None, &fields(&[("endpoint", value)]));
    for bad in [
        "http://mcp.example.com/mcp",
        "file:///etc/passwd",
        "ftp://mcp.example.com/mcp",
        "javascript://alert(1)",
        "https://127.0.0.1/mcp",
        "https://localhost/mcp",
        "https://10.0.0.5/mcp",
        "https://192.168.1.10:8089/services/mcp",
        "https://172.16.0.1/mcp",
        "https://169.254.169.254/latest/meta-data",
        "https://100.64.0.1/mcp",
        "https://[::1]/mcp",
        "https://[fe80::1]/mcp",
        "https://splunk/services/mcp",
        "https://splunk.local/services/mcp",
        "https://splunk.internal/services/mcp",
        "https://splunk.localhost/services/mcp",
        "https://2130706433/mcp",
        "https://0x7f000001/mcp",
        "https://user@mcp.example.com/mcp",
        "https://mcp.example.com@evil.example.com/mcp",
        "https://mcp.example.com/mcp?x=1",
        "https://mcp.example.com/mcp#frag",
        "https://mcp.example.com/a/../mcp",
        "https://mcp.example.com/./mcp",
        "https://mcp.example.com//mcp",
        "https://mcp.example.com/%2e%2e/admin",
        "https://mcp.example.com/%2E%2E/admin",
        "https://mcp.example.com/a%2fb",
        "https://mcp.example.com/a%5Cb",
        "https://mcp.example.com/a%25b",
        "https://mcp.example.com/a%zz",
        "https://mcp.example.com/a\\b",
        "https://mcp.example.com/a b",
        "https://mcp.example.com/{x}",
        "https://mcp.example.com:0/mcp",
        "https://mcp.example.com:65536/mcp",
        "https://mcp.example.com:+1/mcp",
        "https://mcp.example.com:8089:1/mcp",
        "https://.example.com/mcp",
        "https://exa..mple.com/mcp",
        "https://",
        "/",
    ] {
        assert!(url(bad).is_err(), "{bad:?} is refused, got {:?}", url(bad));
    }
    assert_eq!(url("https://8.8.8.8:8089/services/mcp").unwrap(), "https://8.8.8.8:8089/services/mcp", "a public IPv4 address");
}

/// Review 1 minors #4/#5: path parameters on a dot piece, a NUL or
/// control escape, and a host written as numbers that is not a plain
/// dotted IPv4 address are refused when the profile is saved.
#[test]
fn path_parameters_control_escapes_and_numeric_hosts_are_refused() {
    let manifest = parse(custom("https://{endpoint}", endpoint()));
    let url = |value: &str| manifest.remote_mcp_url(None, &fields(&[("endpoint", value)]));
    for bad in [
        "https://mcp.example.com/..;/admin",
        "https://mcp.example.com/a/.;x/mcp",
        "https://mcp.example.com/a%00b",
        "https://mcp.example.com/a%0Ab",
        "https://mcp.example.com/a%7fb",
        "https://127.1/mcp",
        "https://0x7f.1/mcp",
        "https://0177.0.0.1/mcp",
        "https://0x7f000001/mcp",
        "https://2130706433/mcp",
    ] {
        assert!(url(bad).is_err(), "{bad:?} is refused, got {:?}", url(bad));
    }
    assert!(url("https://mcp.example.com/a;v=1/mcp").is_ok(), "a plain piece with parameters stays");
    assert!(url("https://mcp.example.com/a%20b").is_ok(), "an escaped space is no traversal");
    assert!(url("https://mcp.example.com/127.1/mcp").is_ok(), "numbers in the path are the path's");
}

/// Review 1 P2-1: a refusal names the member's own field by its label and
/// says why in plain words: no manifest key, no address, nothing that
/// reads as code (a dotted or snake_case name, a backtick, a brace).
#[test]
fn a_refused_address_is_said_by_its_field_label_in_plain_words() {
    let splunk = shipped("splunk");
    let developer = regex::Regex::new(r"[`{}<>\[\]]|\b[a-z]+\.[a-z_]+\b|\b[a-z]+_[a-z_]+\b|::").unwrap();
    for (bad, why) in [
        ("https://10.0.0.5:8089/services/mcp", "points at a private, loopback or link-local address"),
        ("https://169.254.169.254:8089/services/mcp", "points at a private, loopback or link-local address"),
        ("https://127.0.0.1:8089/services/mcp", "points at a private, loopback or link-local address"),
        ("https://splunk.localhost:8089/services/mcp", "points at a private, loopback or link-local address"),
        ("https://splunk:8089/services/mcp", "names a host on this machine or its network"),
        ("https://splunk.local:8089/services/mcp", "names a host on this machine or its network"),
        ("https://127.1:8089/services/mcp", "writes its host as a number"),
    ] {
        let said = splunk.remote_mcp_url(None, &fields(&[("endpoint", bad)])).unwrap_err();
        assert!(said.starts_with("MCP server URL ") && said.contains(why), "{bad}: {said}");
        assert!(!said.contains("runtime") && !said.contains("splunk") && !developer.is_match(&said), "{bad}: {said}");
    }
    let said = splunk.remote_mcp_url(None, &fields(&[("endpoint", "http://acme.splunkcloud.com:8089/services/mcp")])).unwrap_err();
    assert!(!developer.is_match(&said) || said.contains("https://"), "{said}");
}

#[test]
fn a_saved_profile_is_checked_as_the_hub_fills_it() {
    let manifest = parse(custom("https://{endpoint}", endpoint()));
    assert!(manifest.check_profile_fields(None, &fields(&[("endpoint", "mcp.example.com/services/mcp")])).is_ok(), "https:// left out");
    assert!(manifest.check_profile_fields(None, &fields(&[("endpoint", "https://mcp.example.com/services/mcp")])).is_ok());
    assert!(manifest.check_profile_fields(None, &fields(&[("endpoint", "http://mcp.example.com/services/mcp")])).is_err());
    assert!(manifest.check_profile_fields(None, &BTreeMap::new()).unwrap_err().contains("required"));
    assert!(manifest.check_profile_fields(None, &fields(&[("endpoint", "mcp.example.com/\nX: 1")])).is_err(), "one line");
}

#[test]
fn normalizing_never_doubles_a_scheme_or_a_slash() {
    assert_eq!(normalize_custom_host_url("f", "a.example.com").unwrap(), "https://a.example.com");
    assert_eq!(normalize_custom_host_url("f", "HtTpS://a.example.com//").unwrap(), "https://a.example.com");
    assert_eq!(normalize_custom_host_url("f", " https://a.example.com/x/ ").unwrap(), "https://a.example.com/x");
    for bad in ["http://a.example.com", "ws://a.example.com", "https:///", "", "   ", "https://"] {
        assert!(normalize_custom_host_url("f", bad).is_err(), "{bad:?}");
    }
    assert!(check_custom_remote_mcp_url("f", "https://a.example.com:8089/services/mcp").is_ok());
    assert!(check_custom_remote_mcp_url("f", "https://a.example.com/").is_ok(), "a trailing `/` alone");
}

// ------------------------------------------------------------------ Splunk

#[test]
fn splunk_is_the_members_own_splunk_mcp_server() {
    let splunk = shipped("splunk");
    assert_eq!(splunk.check(None, true), Ok(()));
    assert_eq!(splunk.id, "dev.pill.splunk");
    assert!(splunk.custom_host());
    assert_eq!(splunk.runtime.remote_mcp_url.as_deref(), Some("https://{endpoint}"));
    let key = splunk.remote_mcp_api_key(None).unwrap();
    assert_eq!((key.env.as_str(), key.header), ("SPLUNK_MCP_TOKEN", "authorization"));
    // Splunk documents no readOnlyHint: Read-only is its explicit list of
    // reads, the setup check among them, never a search.
    assert_eq!(splunk.way(None).unwrap().remote_mcp_api_key.map(|spec| spec.read_only_enforcement()), Some(ApiKeyReadOnlyEnforcement::ToolAllowlist));
    let reads = key.read_only_tools.clone().expect("an allowlist");
    assert_eq!(reads.len(), 33);
    assert!(reads.iter().any(|tool| tool == "splunk_get_info"));
    for write in ["splunk_run_query", "splunk_run_saved_search", "splunk_submit_query", "splunk_cancel_query"] {
        assert!(!reads.iter().any(|tool| tool == write), "{write} is Standard-only");
    }
    assert_eq!(key.test_tool.as_ref().map(|tool| tool.name.as_str()), Some("splunk_get_info"));
    let url = |value: &str| splunk.remote_mcp_url(None, &fields(&[("endpoint", value)]));
    // Splunk Web (443) and the management port (8089), both official forms.
    assert_eq!(url("https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp").unwrap(), "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp");
    assert_eq!(url("acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp").unwrap(), "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp");
    assert_eq!(url("https://acme.splunkcloud.com:8089/services/mcp").unwrap(), "https://acme.splunkcloud.com:8089/services/mcp");
    assert_eq!(url("splunk.example.com:8089/services/mcp/").unwrap(), "https://splunk.example.com:8089/services/mcp");
    assert_eq!(url("https://splunk.example.com:8000/ja-JP/splunkd/__raw/services/mcp").unwrap(), "https://splunk.example.com:8000/ja-JP/splunkd/__raw/services/mcp");
    for bad in [
        "https://acme.splunkcloud.com/",
        "https://acme.splunkcloud.com/services/collector",
        "https://acme.splunkcloud.com/en-US/splunkd/__raw/services/mcp/../../admin",
        "https://acme.splunkcloud.com/services/mcp?output_mode=json",
        "http://acme.splunkcloud.com:8089/services/mcp",
        "https://10.1.2.3:8089/services/mcp",
        "https://splunk:8089/services/mcp",
        "https://user@acme.splunkcloud.com/services/mcp",
    ] {
        assert!(splunk.check_profile_fields(None, &fields(&[("endpoint", bad)])).is_err() || url(bad).is_err(), "{bad:?}");
    }
    assert!(splunk.check_profile_fields(None, &fields(&[("endpoint", "https://acme.splunkcloud.com/services/collector")])).is_err(), "the pattern holds the path");
}

/// A key's check tool that reads no key says so
/// (`remote_mcp_api_key.test_reaches_only`), in the schema too; left out, it
/// proves the key.
#[test]
fn a_check_tool_that_reads_no_key_says_so() {
    let mut value = custom("https://{endpoint}", endpoint());
    assert!(!parse(value.clone()).remote_mcp_api_key(None).unwrap().test_reaches_only);
    value["auth"]["remote_mcp_api_key"]["test_reaches_only"] = json!(true);
    passes(value.clone());
    assert!(parse(value).remote_mcp_api_key(None).unwrap().test_reaches_only);
    let schema: Value = serde_json::from_str(include_str!("../../../docs/plugins/pill-plugin.schema.json")).unwrap();
    let spec = &schema["$defs"]["remote_mcp_api_key_spec"];
    assert_eq!(spec["properties"]["test_reaches_only"]["type"], "boolean");
    assert!(spec["propertyNames"]["enum"].as_array().unwrap().contains(&json!("test_reaches_only")));
}
