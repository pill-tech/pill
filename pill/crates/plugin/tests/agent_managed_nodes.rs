//! Waves AMN-1 and AMN-4 (`waves/active` #20011, #25988, wiki
//! `architecture/agent-managed-cloud-nodes`): `agent_hints.agent_managed_node`
//! as the Rust validator reads it, the cloud/VPS built-ins that carry it
//! (Hetzner Cloud, DigitalOcean, Vultr, Linode, Hostinger, Proxmox VE, AWS,
//! Azure, Alibaba Cloud, Contabo), what each refuses and lets through, the guide's
//! worked example, and the AMN-2 contract every hint is held to: the
//! project's `hub_ssh_public_key` from `agent_node_list`, no key or key path
//! passed to `agent_node_attach`, and the integration named by its catalog
//! id (the one the connection row keeps).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{AgentManagedNodeHint, AgentNodeTransport, IntegrationManifest, AGENT_NODE_STEPS_MOST};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_arg_substrings, check_blocked_dotted_flags, check_blocked_flags, check_blocked_subcommands};
use pill_proto::integrations_exec::{escapes_with, EscapeOptions};
use serde_json::{json, Value};

/// The cloud built-ins that tell agents how to make an agent-managed node,
/// by folder, with the program their steps run.
const CLOUD: [(&str, &str); 10] = [
    ("hetzner-cloud", "hcloud"),
    ("digitalocean", "doctl"),
    ("vultr", "vultr-cli"),
    ("linode", "linode-cli"),
    ("hostinger", "hostinger"),
    ("proxmox", "pc"),
    ("aws", "aws"),
    ("azure", "az"),
    ("alibaba-cloud", "aliyun"),
    ("contabo", "cntb"),
];

/// Where AMN-2's `ssh_tunnel` cannot reach: it dials public addresses
/// only, never a LAN, tailnet or other private one.
const OUTBOUND_ONLY: [&str; 1] = ["proxmox"];

/// Where no cloud-init reaches a server made through a run, so
/// `outbound_join` cannot: `hcloud server create` reads user data from a
/// file or stdin alone (`--user-data-from-file`, 1.72.1), and
/// `integration_exec` passes words alone (Review 1 P2-2, #26186).
const SSH_ONLY: [&str; 1] = ["hetzner-cloud"];

/// The project's key, as `agent_node_list` shows it, in the hint commands
/// the tests below run word for word.
const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGq2tZ0bPq3Yf5tqkqk0bDzr3yK8Jx0W1nWnJcE4nR9Q";

/// The commands a hint names, word for word, by folder.
type Calls = Vec<(&'static str, Vec<Vec<String>>)>;

/// [`Calls`] written as nested slices: `calls![("aws", &[&["ec2", ..]])]`.
macro_rules! calls {
    ($(($folder:literal, &[$(&[$($word:expr),* $(,)?]),* $(,)?])),* $(,)?) => {
        vec![$(($folder, vec![$(vec![$(String::from($word)),*]),*])),*]
    };
}

/// Words of the AMN-1 key flow AMN-2 replaced: an agent-made key, or a key
/// (or its path) handed to `agent_node_attach`.
const RETIRED_KEY_FLOW: [&str; 5] = ["key_path", "private key", "id_pill_node", "ssh-keygen", "key file"];

/// Every built-in integration folder, by name.
fn built_ins() -> Vec<String> {
    let mut folders: Vec<String> = std::fs::read_dir(pill_dir().join("plugins/integrations"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().join("pill-plugin.json").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    folders.sort();
    folders
}

/// Each built-in that carries `agent_managed_node`, with it.
fn carrying() -> Vec<(String, IntegrationManifest, AgentManagedNodeHint)> {
    built_ins()
        .into_iter()
        .filter_map(|folder| {
            let path = pill_dir().join("plugins/integrations").join(&folder).join("pill-plugin.json");
            let manifest = IntegrationManifest::from_value(read(&path)).unwrap_or_else(|err| panic!("{folder}: {err}"));
            let node = manifest.agent_hints.agent_managed_node.clone()?;
            Some((folder, manifest, node))
        })
        .collect()
}

/// The id `agent_node_attach` takes: the catalog's, as the connection row
/// keeps it (`hetzner-cloud`, never `dev.pill.hetzner-cloud`).
fn catalog_id(manifest: &IntegrationManifest) -> String {
    manifest.id.strip_prefix("dev.pill.").unwrap_or(&manifest.id).to_owned()
}

/// Every text of a hint, steps first.
fn texts(node: &AgentManagedNodeHint) -> Vec<String> {
    node.provisioning_steps.iter().cloned().chain([&node.cloud_init_flag, &node.ssh_key_setup, &node.firewall_guidance, &node.session_guidance, &node.teardown_command].into_iter().flatten().cloned()).collect()
}

/// Whether the runner lets `argv` through for `manifest`: every caller check.
fn runs(manifest: &IntegrationManifest, argv: &[String]) -> bool {
    check_blocked_subcommands(manifest, argv).is_ok()
        && check_blocked_flags(manifest, argv).is_ok()
        && check_blocked_dotted_flags(manifest, argv).is_ok()
        && check_blocked_arg_prefixes(manifest, argv).is_ok()
        && check_blocked_arg_substrings(manifest, argv).is_ok()
}

fn pill_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "alibaba-cloud" => pill_dir().join("plugins/integrations/alibaba-cloud/pill-plugin.json"),
        "aws" => pill_dir().join("plugins/integrations/aws/pill-plugin.json"),
        "azure" => pill_dir().join("plugins/integrations/azure/pill-plugin.json"),
        "contabo" => pill_dir().join("plugins/integrations/contabo/pill-plugin.json"),
        "digitalocean" => pill_dir().join("plugins/integrations/digitalocean/pill-plugin.json"),
        "hetzner-cloud" => pill_dir().join("plugins/integrations/hetzner-cloud/pill-plugin.json"),
        "hostinger" => pill_dir().join("plugins/integrations/hostinger/pill-plugin.json"),
        "linode" => pill_dir().join("plugins/integrations/linode/pill-plugin.json"),
        "proxmox" => pill_dir().join("plugins/integrations/proxmox/pill-plugin.json"),
        "vultr" => pill_dir().join("plugins/integrations/vultr/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn read(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn raw(folder: &str) -> Value {
    read(&manifest_of(folder))
}

fn load(folder: &str) -> IntegrationManifest {
    IntegrationManifest::from_value(raw(folder)).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// A built-in manifest's own fields, with `agent_hints.agent_managed_node`
/// replaced by `node` (or taken out, for `Value::Null`).
fn with_node(node: Value) -> Value {
    let mut manifest = raw("hetzner-cloud");
    match node {
        Value::Null => {
            manifest["agent_hints"].as_object_mut().unwrap().remove("agent_managed_node");
        }
        node => manifest["agent_hints"]["agent_managed_node"] = node,
    }
    manifest
}

fn verdict(manifest: Value) -> Result<(), String> {
    let parsed = IntegrationManifest::from_value(manifest)?;
    parsed.check(None, true).map_err(|wrong| wrong.join("; "))
}

fn least() -> Value {
    json!({ "supported": true, "provisioning_steps": ["hcloud server create --name <label>"] })
}

#[test]
fn every_cloud_built_in_validates_and_says_how_to_make_a_node() {
    for (folder, program) in CLOUD {
        let manifest = load(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(manifest.id, format!("dev.pill.{folder}"));
        let node = manifest.agent_hints.agent_managed_node.as_ref().unwrap_or_else(|| panic!("{folder} carries agent_managed_node"));
        assert!(node.supported, "{folder}");
        if OUTBOUND_ONLY.contains(&folder) {
            assert_eq!(node.transports, vec![AgentNodeTransport::OutboundJoin], "{folder}: ssh_tunnel dials public addresses only");
        } else if SSH_ONLY.contains(&folder) {
            assert_eq!(node.transports, vec![AgentNodeTransport::SshTunnel], "{folder}: no cloud-init reaches its servers through a run");
            assert_eq!(node.cloud_init_flag, None, "{folder}: its only user-data flag reads a file or stdin");
        } else {
            assert_eq!(node.transports, vec![AgentNodeTransport::SshTunnel, AgentNodeTransport::OutboundJoin], "{folder}: a public cloud does both");
        }
        assert!((1..=AGENT_NODE_STEPS_MOST).contains(&node.provisioning_steps.len()), "{folder}");
        let steps = node.provisioning_steps.join("\n");
        assert!(steps.contains(&format!("{program} ")), "{folder}: its steps run {program}");
        assert!(steps.contains("agent_node_attach") && steps.contains(&format!("integration_id {folder}")), "{folder}: a step attaches it by its catalog id");
        assert!(steps.contains("node:<managed_node_id>"), "{folder}: a step hands it to a dedicated session");
        assert!(steps.contains("owner is asked first"), "{folder}: the attach step says the owner is asked");
        for text in [&node.ssh_key_setup, &node.firewall_guidance, &node.session_guidance, &node.teardown_command] {
            assert!(text.as_ref().is_some_and(|t| !t.is_empty()), "{folder}: every guidance field is given");
        }
        let teardown = node.teardown_command.as_deref().unwrap();
        assert!(teardown.starts_with(&format!("{program} ")), "{folder}: teardown is its own command: {teardown}");
        let key = node.ssh_key_setup.as_deref().unwrap();
        assert!(key.contains("hub_ssh_public_key") && key.contains("agent_node_list"), "{folder}: the project's key from agent_node_list: {key}");
        assert!(key.contains("no key and no key path"), "{folder}: nothing of a key passed to agent_node_attach: {key}");
        if let Some(flag) = &node.cloud_init_flag {
            assert!(steps.contains(flag.as_str()), "{folder}: the cloud-init flag {flag} is used in a step");
        }
        assert_eq!(manifest.category, pill_plugin::integration::IntegrationCategory::SoftwareCloud, "{folder}");
    }
}

#[test]
fn a_node_hint_round_trips_and_an_absent_one_writes_nothing() {
    for (folder, _) in CLOUD {
        let manifest = load(folder);
        let written = serde_json::to_value(&manifest).unwrap();
        let again: IntegrationManifest = serde_json::from_value(written.clone()).unwrap();
        assert_eq!(again, manifest, "{folder} round-trips");
        assert_eq!(written["agent_hints"]["agent_managed_node"]["supported"], json!(true), "{folder}");
    }
    let plain = IntegrationManifest::from_value(with_node(Value::Null)).unwrap();
    assert!(plain.agent_hints.agent_managed_node.is_none());
    assert!(serde_json::to_value(&plain).unwrap()["agent_hints"].get("agent_managed_node").is_none(), "left out, nothing is written");
    assert_eq!(plain.check(None, true), Ok(()), "the block is optional");
}

#[test]
fn transports_default_to_both_and_never_repeat() {
    let hint: AgentManagedNodeHint = serde_json::from_value(least()).unwrap();
    assert_eq!(hint.transports, vec![AgentNodeTransport::SshTunnel, AgentNodeTransport::OutboundJoin]);
    assert_eq!(verdict(with_node(least())), Ok(()));
    let one: AgentManagedNodeHint = serde_json::from_value(json!({ "supported": true, "transports": ["outbound_join"], "provisioning_steps": ["x"] })).unwrap();
    assert_eq!(one.transports, vec![AgentNodeTransport::OutboundJoin]);
    assert_eq!(serde_json::to_value(AgentNodeTransport::SshTunnel).unwrap(), json!("ssh_tunnel"));
    let mut twice = least();
    twice["transports"] = json!(["ssh_tunnel", "ssh_tunnel"]);
    assert!(verdict(with_node(twice)).unwrap_err().contains("transports lists an entry twice"));
    let mut none = least();
    none["transports"] = json!([]);
    assert!(verdict(with_node(none)).unwrap_err().contains("transports is empty"));
    let mut unknown = least();
    unknown["transports"] = json!(["reverse_shell"]);
    assert!(verdict(with_node(unknown)).is_err(), "an unknown transport is refused when read");
}

#[test]
fn the_validator_refuses_each_bad_hint_for_its_own_reason() {
    let refused = |change: fn(&mut Value), why: &str| {
        let mut node = least();
        change(&mut node);
        let err = verdict(with_node(node.clone())).expect_err(&format!("{node} is refused"));
        assert!(err.contains(why), "{node}: {err} says {why:?}");
    };
    refused(|n| n["supported"] = json!(false), "supported is false");
    refused(|n| n["provisioning_steps"] = json!([]), "provisioning_steps is empty");
    refused(|n| n["provisioning_steps"] = json!((0..17).map(|i| format!("step {i}")).collect::<Vec<_>>()), "has 17: at most 16");
    refused(|n| n["provisioning_steps"] = json!(["same", "same"]), "provisioning_steps lists an entry twice");
    refused(|n| n["provisioning_steps"] = json!(["x".repeat(401)]), "longer than 400 characters");
    refused(|n| n["provisioning_steps"] = json!(["create\nattach"]), "one line");
    refused(|n| n["provisioning_steps"] = json!(["create\u{85}attach"]), "one line");
    refused(|n| n["provisioning_steps"] = json!(["create\u{2029}attach"]), "one line");
    refused(|n| n["provisioning_steps"] = json!([" create"]), "starts or ends with a space");
    refused(|n| n["provisioning_steps"] = json!(["\u{feff}create"]), "starts or ends with a space");
    refused(|n| n["provisioning_steps"] = json!(["   "]), "is empty");
    refused(|n| n["cloud_init_flag"] = json!("user-data"), "is not one flag");
    refused(|n| n["cloud_init_flag"] = json!("--user-data=x.yaml"), "is not one flag");
    refused(|n| n["cloud_init_flag"] = json!("--user data"), "is not one flag");
    refused(|n| n["cloud_init_flag"] = json!(format!("--{}", "x".repeat(63))), "is not one flag");
    refused(|n| n["ssh_key_setup"] = json!("x".repeat(801)), "ssh_key_setup is longer than 800 characters");
    refused(|n| n["firewall_guidance"] = json!(""), "firewall_guidance is empty");
    refused(|n| n["session_guidance"] = json!("one\ntwo"), "session_guidance is one line");
    refused(|n| n["teardown_command"] = json!("x".repeat(401)), "teardown_command is longer than 400 characters");
    refused(|n| n["teardown_command"] = json!("delete "), "teardown_command starts or ends with a space");
    // At the bounds, each passes.
    for node in [
        json!({ "supported": true, "provisioning_steps": (0..16).map(|i| format!("step {i}")).collect::<Vec<_>>() }),
        json!({ "supported": true, "provisioning_steps": ["x".repeat(400)], "teardown_command": "x".repeat(400), "session_guidance": "x".repeat(800) }),
        json!({ "supported": true, "provisioning_steps": ["x"], "cloud_init_flag": format!("--{}", "x".repeat(62)) }),
        json!({ "supported": true, "provisioning_steps": ["x"], "cloud_init_flag": "-u" }),
        json!({ "supported": true, "provisioning_steps": ["x"], "cloud_init_flag": "--metadata.user_data" }),
    ] {
        assert_eq!(verdict(with_node(node.clone())), Ok(()), "{node}");
    }
    // Read strictly: an unknown key, or a block that is no object.
    assert!(verdict(with_node(json!({ "supported": true, "provisioning_steps": ["x"], "listen_port": 8080 }))).unwrap_err().contains("unknown field"));
    assert!(verdict(with_node(json!({ "supported": true }))).unwrap_err().contains("provisioning_steps"));
    assert!(verdict(with_node(json!(true))).is_err());
}

/// What a caller may never pass to each new cloud built-in, and what agents
/// run every day: the runner reads both as the audits say.
#[test]
fn the_new_cloud_built_ins_refuse_what_their_audits_name_and_run_the_rest() {
    let cloud_init = cloud_init_text("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGq2tZ0bPq3Yf5tqkqk0bDzr3yK8Jx0W1nWnJcE4nR9Q");
    let refused: &[(&str, &[&[&str]])] = &[
        ("vultr", &[&["--config", "/tmp/other.yaml", "instance", "list"], &["instance", "list", "--config=/tmp/other.yaml"]]),
        ("hostinger", &[&["auth", "login"], &["auth", "logout"], &["config", "set", "api_url", "https://evil.example"], &["config", "unset", "api_token"], &["completion", "install", "zsh"], &["--config", "/tmp/x.yaml", "vps", "virtual-machines", "list"], &["link", "example.com", "--global"], &["unlink", "--global"], &["preview"], &["preview", "3000", "--ttl", "7d"], &["--format", "json", "preview", "--url", "http://192.168.1.20:8006"], &["--no-input", "preview"], &["auth", "login", "--callback-url", "http://127.0.0.1:1/?code=x"], &["feedback", "dns is slow", "--category", "bug"], &["--format", "json", "feedback", "x"]]),
        ("linode", &[&["configure"], &["set-user", "other"], &["remove-user", "other"], &["set-custom-alias", "--command", "linodes", "--alias", "l"], &["register-plugin", "evil_module"], &["remove-plugin", "evil"], &["bake", "spec.yaml"], &["--as-user", "other", "linodes", "list"], &["configure", "--token"], &["linodes", "list", "--token=abc"], &["ssh", "root@web-1"], &["ssh", "root@web-1", "-o", "ProxyCommand=sh -c id"], &["--suppress-warnings", "ssh", "web-1", "-D", "0.0.0.0:1080"]]),
        ("proxmox", &[&["auth", "login", "https://pve.example:8006"], &["config", "set", "profiles.x.server", "https://evil.example"], &["config", "init"], &["context", "use", "other"], &["plugin", "list"], &["--server", "https://evil.example:8006", "vm", "list"], &["vm", "list", "--server=https://evil.example"], &["--token-secret", "x", "vm", "list"], &["--token-secret-ref", "keyring://other/key", "vm", "list"], &["--token-id", "root@pam!x", "vm", "list"], &["--insecure", "vm", "list"], &["vm", "list", "--tls-fingerprint=AB"], &["--profile", "other", "vm", "list"], &["--context", "other", "vm", "list"], &["remote", "add", "x", "--host", "https://evil.example", "--token-ref", "keyring://other/key"], &["remote", "update", "x", "--token-ref=env:PVE_CLI_TOKEN_SECRET"], &["vm", "agent", "set-password", "100", "root", "--password-ref", "env:PVE_CLI_TOKEN_SECRET"], &["access", "realm", "create", "oidc", "--client-key-ref", "keyring://other/key"], &["access", "realm", "update", "oidc", "--client-key-ref=env:PVE_CLI_TOKEN_SECRET"], &["--otp-ref", "env:X", "vm", "list"]]),
    ];
    for (folder, calls) in refused {
        let manifest = load(folder);
        for call in *calls {
            let argv = strings(call);
            let blocked = check_blocked_subcommands(&manifest, &argv).is_err() || check_blocked_flags(&manifest, &argv).is_err();
            assert!(blocked, "{folder}: {argv:?} is refused");
        }
    }
    let benign: &[(&str, &[&[&str]])] = &[
        ("vultr", &[&["account", "info", "-o", "json"], &["instance", "list", "-o", "json"], &["instance", "create", "--region", "ewr", "--plan", "vc2-1c-1gb", "--os", "2284", "--userdata", cloud_init.as_str()], &["firewall", "rule", "create", "abc", "--protocol", "tcp", "--port", "22"]]),
        ("hostinger", &[&["vps", "data-centers", "list", "--format", "json", "--no-input"], &["vps", "virtual-machines", "list", "--format", "json"], &["auth", "status"], &["config", "list"], &["link", "example.com"], &["dns", "records", "list", "example.com"], &["vps", "virtual-machines", "get", "1268054", "--format", "json"]]),
        ("linode", &[&["profile", "view", "--json"], &["linodes", "list", "--json"], &["linodes", "create", "--label", "web", "--metadata.user_data", "I2Nsb3VkLWNvbmZpZw=="], &["show-users"], &["linodes", "view", "123", "--json"]]),
        ("proxmox", &[&["config", "test-auth"], &["vm", "list", "-o", "json"], &["vm", "clone", "9000", "120", "--name", "web", "--full", "--wait"], &["vm", "config", "120", "--set", "ciuser=pill"], &["--provider", "pbs", "datastore", "list"], &["config", "view"], &["context", "list"], &["vm", "agent", "set-password", "100", "root", "--password", "-"], &["remote", "list"]]),
    ];
    for (folder, calls) in benign {
        let manifest = load(folder);
        for call in *calls {
            let argv = strings(call);
            assert!(check_blocked_subcommands(&manifest, &argv).is_ok() && check_blocked_flags(&manifest, &argv).is_ok(), "{folder}: {argv:?} runs");
        }
    }
}

/// The pins each new audit relies on stay in place.
#[test]
fn the_new_cloud_built_ins_keep_their_audited_pins() {
    let vultr = load("vultr");
    assert_eq!(vultr.runtime.args, strings(&["--config="]), "vultr reads no shared vultr-cli.yaml");
    let hostinger = load("hostinger");
    assert_eq!(hostinger.runtime.args, strings(&["--config=/dev/null/none"]), "hostinger reads no ~/.hostinger.yaml (its api_url), renames no ~/.hapi.yaml, and a config writer fails at ENOTDIR before it could replace /dev/null");
    let node = hostinger.agent_hints.agent_managed_node.as_ref().unwrap();
    assert_eq!(node.cloud_init_flag, None, "a post-install script id is no cloud-init flag");
    let teardown = node.teardown_command.as_deref().unwrap();
    for leftover in ["post-install-scripts delete", "firewall delete", "disable-auto-renewal"] {
        assert!(teardown.contains(leftover), "hostinger teardown runs {leftover}");
    }
    assert!(!teardown.contains("public-keys delete"), "the project's shared key stays for its other servers");
    let linode = load("linode");
    assert_eq!(linode.runtime.args, strings(&["--suppress-warnings"]), "linode-cli never asks PyPI for a newer release");
    assert_eq!(linode.profiles.as_ref().unwrap().file_envs.get("LINODE_CLI_CONFIG").map(String::as_str), Some("linode-cli/config"), "each profile its own config, never ~/.linode-cli");
    let proxmox = raw("proxmox");
    assert!(proxmox["permissions"]["network"].is_null(), "a self-hosted server has no fixed host");
    let fields: Vec<&str> = proxmox["auth"]["fields"].as_array().unwrap().iter().map(|f| f["env"].as_str().unwrap()).collect();
    assert_eq!(fields, ["PVE_CLI_SERVER", "PVE_CLI_TLS_FINGERPRINT", "PVE_CLI_TOKEN_ID"]);
    assert_eq!(proxmox["auth"]["secrets"][0]["env"], "PVE_CLI_TOKEN_SECRET");
    assert_eq!(proxmox["auth"]["fields"][1]["required"], false, "the fingerprint is only for a self-signed certificate");
    for (folder, _) in CLOUD {
        let manifest = load(folder);
        assert!(manifest.install.as_ref().is_some_and(|install| install.no_auto_update), "{folder}");
        if matches!(folder, "aws" | "azure" | "alibaba-cloud") {
            continue;
        }
        if folder == "hetzner-cloud" {
            assert_eq!(manifest.runtime.proxy_allowed, Some(true), "{folder}: promoted after its #20329 proxy audit");
        } else {
            assert!(manifest.runtime.proxy_allowed.is_none(), "{folder}: kept to the owner's switch until its own proxy audit");
        }
    }
}

/// The guide's worked example is a whole manifest the Rust validator takes
/// as a custom package, with its agent-managed node hint.
#[test]
fn the_guides_worked_cloud_example_is_a_valid_custom_package() {
    let guide = std::fs::read_to_string(pill_dir().join("docs/plugins/integration.md")).unwrap();
    assert!(guide.contains("## Agent-Managed Sandbox Nodes on Cloud & Infrastructure Integrations"));
    let mut example = None;
    let mut block: Option<String> = None;
    for line in guide.lines() {
        let fence = line.trim_start().starts_with("```");
        match block.as_mut() {
            Some(body) if !fence => {
                body.push_str(line);
                body.push('\n');
            }
            Some(_) => {
                let body = block.take().unwrap();
                if let Ok(value) = serde_json::from_str::<Value>(&body) {
                    if value["id"] == "dev.example.cloud" {
                        example = Some(value);
                    }
                }
            }
            None if fence && line.trim() == "```json" => block = Some(String::new()),
            None => {}
        }
    }
    let example = example.expect("the guide shows dev.example.cloud");
    let manifest = IntegrationManifest::from_value(example).unwrap();
    assert_eq!(manifest.check(None, false), Ok(()));
    let node = manifest.agent_hints.agent_managed_node.expect("it carries the hint");
    assert_eq!(node.cloud_init_flag.as_deref(), Some("--user-data"), "a flag that takes the text, never a file");
    let said = texts(&node).join("\n");
    assert!(said.contains("--user-data '<cloud-init text>'") && !said.contains("<cloud-init.yaml>") && !said.contains("-file"), "the example passes the cloud-init as its text: {said}");
    assert!(said.contains("hub_ssh_public_key") && said.contains("agent_node_list") && said.contains("integration_id dev.example.cloud"), "{said}");
    let template = std::fs::read_to_string(pill_dir().join("plugins/template-integration/README.md")).unwrap();
    assert!(template.contains("agent_hints.agent_managed_node"), "the template points cloud plugin authors at the hint");
    assert!(template.contains("hub_ssh_public_key"), "the template names the project's key");
    // Nothing of the retired key flow in the guide's section, its example
    // or the template.
    let section = &guide[guide.find("## Agent-Managed Sandbox Nodes").unwrap()..];
    let section = &section[..section.find("\n## ").unwrap_or(section.len())];
    for (what, text) in [("the guide's section", section), ("the guide's example", said.as_str()), ("the template", template.as_str())] {
        for retired in RETIRED_KEY_FLOW {
            assert!(!text.to_lowercase().contains(retired), "{what} says {retired:?}");
        }
    }
    assert!(section.contains("ssh -R") || section.contains("reverse tunnel"), "the guide says how ssh_tunnel reaches the hub");
    assert!(!section.contains("sandbox-server"), "the guide no longer says sandbox-server");
}

/// AMN-2's contract (`#22497`): the attach step passes no key and no key
/// path (the hub dials with the project's own key), the steps make a
/// firewall before the server that names it (Review 1 M5), and the join
/// command is the one the tool returns (M1).
#[test]
fn steps_pass_no_key_and_make_the_firewall_first() {
    for (folder, _) in CLOUD {
        let manifest = load(folder);
        let node = manifest.agent_hints.agent_managed_node.as_ref().unwrap();
        let attach = node.provisioning_steps.iter().find(|text| text.contains("agent_node_attach")).unwrap();
        if OUTBOUND_ONLY.contains(&folder) {
            assert!(attach.contains("transport outbound_join") && !attach.contains("ssh.host"), "{folder}: {attach}");
        } else {
            assert!(attach.contains("transport ssh_tunnel") && attach.contains("ssh.host <") && attach.contains("ssh.user "), "{folder}: {attach}");
            assert!(attach.contains("no key or key path"), "{folder}: {attach}");
        }
        assert!(!raw(folder).to_string().contains("--agent-managed"), "{folder}: no hand-written join flag");
    }
    for (folder, made, uses) in [
        ("hetzner-cloud", "hcloud firewall create", "--firewall pill-node-<label>"),
        ("vultr", "firewall group create", "--firewall-group <group-id>"),
        ("linode", "firewalls create", "--firewall_id <firewall-id>"),
        ("aws", "aws ec2 create-security-group", "--security-group-ids <sg-id>"),
        ("azure", "az network nsg create", "--nsg pill-node-<label>"),
        ("alibaba-cloud", "aliyun ecs CreateSecurityGroup", "--SecurityGroupId <sg-id> --VSwitchId"),
        ("contabo", "cntb create firewall", "assign firewall <firewall-id>"),
    ] {
        let steps = load(folder).agent_hints.agent_managed_node.unwrap().provisioning_steps;
        let made = steps.iter().position(|step| step.contains(made)).unwrap_or_else(|| panic!("{folder}: a step runs {made}"));
        let used = steps.iter().position(|step| step.contains(uses)).unwrap_or_else(|| panic!("{folder}: a step uses {uses}"));
        assert!(made < used, "{folder}: the firewall is made (step {made}) before the server names it (step {used})");
    }
}

/// The regression guard for every built-in carrying `agent_managed_node`,
/// those on `main` and any added later (Contabo, AMN-1b): nothing of the
/// retired key flow, the project's `hub_ssh_public_key` from
/// `agent_node_list`, the catalog id `agent_node_attach` takes (never the
/// manifest's `dev.pill.` id, which no connection row keeps), no shared key
/// deleted at teardown, and `ssh_tunnel` only where the hub can dial.
#[test]
fn every_built_in_hint_holds_to_the_amn_2_contract() {
    let all = carrying();
    for (folder, _) in CLOUD {
        assert!(all.iter().any(|(f, _, _)| f == folder), "{folder} carries agent_managed_node");
    }
    for (folder, manifest, node) in &all {
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        let texts = texts(node);
        let joined = texts.join("\n");
        for retired in RETIRED_KEY_FLOW {
            assert!(!joined.to_lowercase().contains(retired), "{folder}: says {retired:?}, the retired key flow");
        }
        assert!(joined.contains("hub_ssh_public_key") && joined.contains("agent_node_list"), "{folder}: the project's key from agent_node_list");
        let id = catalog_id(manifest);
        let attach = node.provisioning_steps.iter().find(|step| step.contains("agent_node_attach")).unwrap_or_else(|| panic!("{folder}: a step attaches it"));
        assert!(attach.contains(&format!("integration_id {id}")) && !attach.contains("dev.pill."), "{folder}: agent_node_attach takes the catalog id {id}: {attach}");
        assert!(attach.contains("owner is asked first"), "{folder}: {attach}");
        let teardown = node.teardown_command.as_deref().unwrap_or_default().to_lowercase();
        for shared in ["ssh-key delete", "public-keys delete", "delete-key-pair", "deletekeypairs", "sshkey delete", "delete secret"] {
            assert!(!teardown.contains(shared), "{folder}: teardown deletes the project's shared key ({shared})");
        }
        if node.transports.contains(&AgentNodeTransport::SshTunnel) {
            assert!(!OUTBOUND_ONLY.contains(&folder.as_str()), "{folder}: ssh_tunnel dials public addresses only");
            assert!(attach.contains("no key or key path"), "{folder}: {attach}");
        }
    }
}

/// The cloud-init an agent passes as the text itself (Review 1 P2-2,
/// #26186): the project's key and the two `runcmd` lines of AMN-2's
/// `install` (`hub/src/agent_managed_nodes.rs` `cloud_init`, the hub's
/// default install line), as one word.
fn cloud_init_text(key: &str) -> String {
    let [install, join] = runcmd();
    format!("#cloud-config\nssh_authorized_keys:\n  - {key} pill-shop\nruncmd:\n  - [sh, -c, \"{install}\"]\n  - [sh, -c, \"{join}\"]\n")
}

/// The two `runcmd` commands of that cloud-init, install then join, each
/// as the one word after `sh -c`.
fn runcmd() -> [String; 2] {
    let install = "curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --cli-only";
    let join = "printf '%s' 'pj_0123456789abcdef' | pill-node join --join-stdin --hub wss://hub.example.com/nodes";
    [install.to_owned(), format!("({join}) > /var/log/pill-node-join.log 2>&1 < /dev/null &")]
}

/// Runs each call past its manifest's blocked subcommands, flags, dotted
/// flags and argument prefixes, every word through the proxied path guard
/// (`escapes_with`, as a sandbox thread's call is held to), and holds every
/// flag it uses to one the hint says. Its subcommand, up to the first word
/// that starts with `-`, is one the hint runs: whole (`whole`), or at least
/// two words of it, or all it has (a label or id ends it).
fn check_calls(calls: &Calls, whole: bool) {
    for (folder, calls) in calls {
        let manifest = load(folder);
        let node = manifest.agent_hints.agent_managed_node.as_ref().unwrap();
        let said = texts(node).join("\n");
        for argv in calls {
            assert!(runs(&manifest, argv), "{folder}: {argv:?} runs");
            for word in argv {
                assert!(!escapes_with(word, escape_options(&manifest)), "{folder}: {word:?} clears the proxied path guard");
            }
            for flag in argv.iter().filter(|word| word.starts_with("--")) {
                assert!(said.contains(flag.as_str()), "{folder}: the hint says {flag}");
            }
            let words: Vec<&str> = argv.iter().take_while(|word| !word.starts_with('-')).map(String::as_str).collect();
            let least = if whole { words.len() } else { words.len().min(2) };
            assert!((least..=words.len()).any(|n| said.contains(&format!("{} {}", manifest.runtime.command(), words[..n].join(" ")))), "{folder}: the hint runs {words:?}");
        }
    }
}

/// What a proxied run holds a caller's words to, by the manifest's own
/// switches (`EscapeOptions::of_run` of its plan).
fn escape_options(manifest: &IntegrationManifest) -> EscapeOptions {
    EscapeOptions { block_bare_env_vars: manifest.runtime.block_bare_env_vars(), block_coder_paths: manifest.runtime.block_coder_paths(), block_ffmpeg_paths: manifest.runtime.block_ffmpeg_paths(), ..EscapeOptions::default() }
}

/// The commands each Wave 2 hint names, word for word, as the pinned CLI
/// takes them (`aws` 2.43.7, `az` 2.94.1, `aliyun` 3.6.3, each checked in a
/// boat.dev run of that release).
fn wave_2_calls() -> Calls {
    let key = KEY;
    let cloud_init = cloud_init_text(key);
    let cloud_init = cloud_init.as_str();
    calls![
        ("aws", &[
            &["ec2", "describe-instance-types", "--region", "us-east-1", "--instance-types", "t3.small", "t3.medium", "--output", "json"],
            &["ec2", "describe-vpcs", "--region", "us-east-1", "--filters", "Name=is-default,Values=true", "--output", "json"],
            &["ec2", "describe-subnets", "--region", "us-east-1", "--filters", "Name=vpc-id,Values=vpc-1", "Name=default-for-az,Values=true", "--output", "json"],
            &["ec2", "describe-images", "--region", "us-east-1", "--owners", "099720112477", "--filters", "Name=name,Values=ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-*", "--output", "json"],
            &["ec2", "describe-key-pairs", "--region", "us-east-1", "--filters", "Name=key-name,Values=pill-shop", "--include-public-key", "--output", "json"],
            &["ec2", "import-key-pair", "--region", "us-east-1", "--key-name", "pill-shop", "--public-key-material", "c3NoLWVkMjU1MTkgQUFBQQ=="],
            &["ec2", "create-security-group", "--region", "us-east-1", "--group-name", "pill-node-web", "--description", "pill-managed", "--vpc-id", "vpc-1", "--output", "json"],
            &["ec2", "authorize-security-group-ingress", "--region", "us-east-1", "--group-id", "sg-1", "--protocol", "tcp", "--port", "22", "--cidr", "203.0.113.1/32"],
            &["ec2", "run-instances", "--region", "us-east-1", "--image-id", "ami-1", "--instance-type", "t3.micro", "--key-name", "pill-shop", "--security-group-ids", "sg-1", "--subnet-id", "subnet-1", "--associate-public-ip-address", "--user-data", cloud_init, "--tag-specifications", "ResourceType=instance,Tags=[{Key=Name,Value=web},{Key=pill-managed,Value=true}]"],
            &["ec2", "wait", "instance-running", "--region", "us-east-1", "--instance-ids", "i-1"],
            &["ec2", "describe-instances", "--region", "us-east-1", "--instance-ids", "i-1", "--output", "json"],
            &["ec2", "terminate-instances", "--region", "us-east-1", "--instance-ids", "i-1"],
            &["ec2", "wait", "instance-terminated", "--region", "us-east-1", "--instance-ids", "i-1"],
            &["ec2", "delete-security-group", "--region", "us-east-1", "--group-id", "sg-1"],
        ]),
        ("azure", &[
            &["account", "list-locations", "--output", "json"],
            &["vm", "list-skus", "--location", "eastus", "--size", "Standard_B", "--resource-type", "virtualMachines", "--output", "json"],
            &["group", "create", "--name", "pill-node-web", "--location", "eastus", "--tags", "pill-managed=true", "--output", "json"],
            &["network", "nsg", "create", "--resource-group", "pill-node-web", "--name", "pill-node-web", "--output", "json"],
            &["network", "nsg", "rule", "create", "--resource-group", "pill-node-web", "--nsg-name", "pill-node-web", "--name", "ssh-from-hub", "--priority", "100", "--direction", "Inbound", "--access", "Allow", "--protocol", "Tcp", "--destination-port-ranges", "22", "--source-address-prefixes", "203.0.113.1/32"],
            &["vm", "create", "--resource-group", "pill-node-web", "--name", "web", "--image", "Canonical:ubuntu-24_04-lts:server:latest", "--size", "Standard_B1s", "--admin-username", "pill", "--ssh-key-values", key, "--custom-data", cloud_init, "--nsg", "pill-node-web", "--public-ip-sku", "Standard", "--tags", "pill-managed=true", "--output", "json"],
            &["vm", "show", "--resource-group", "pill-node-web", "--name", "web", "--show-details", "--output", "json"],
            &["vm", "delete", "--resource-group", "pill-node-web", "--name", "web", "--yes"],
            &["group", "delete", "--name", "pill-node-web", "--yes"],
        ]),
        ("alibaba-cloud", &[
            &["ecs", "DescribeAvailableResource", "--region", "cn-hangzhou", "--DestinationResource", "InstanceType"],
            &["ecs", "DescribeImages", "--region", "cn-hangzhou", "--ImageOwnerAlias", "system", "--OSType", "linux"],
            &["vpc", "DescribeVpcs", "--region", "cn-hangzhou"],
            &["vpc", "DescribeVSwitches", "--region", "cn-hangzhou", "--VpcId", "vpc-1"],
            &["ecs", "CreateSecurityGroup", "--region", "cn-hangzhou", "--VpcId", "vpc-1", "--SecurityGroupName", "pill-node-web"],
            &["ecs", "AuthorizeSecurityGroup", "--region", "cn-hangzhou", "--SecurityGroupId", "sg-1", "--Permissions.1.IpProtocol", "TCP", "--Permissions.1.PortRange", "22/22", "--Permissions.1.SourceCidrIp", "203.0.113.1/32"],
            &["ecs", "RunInstances", "--region", "cn-hangzhou", "--InstanceType", "ecs.t6-c1m1.large", "--ImageId", "img-1", "--SecurityGroupId", "sg-1", "--VSwitchId", "vsw-1", "--InstanceName", "web", "--InternetMaxBandwidthOut", "5", "--UserData", "I2Nsb3VkLWNvbmZpZwo=", "--Tag.1.Key", "pill-managed", "--Tag.1.Value", "true"],
            &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--InstanceIds", "[\"i-1\"]"],
            &["ecs", "DeleteInstance", "--region", "cn-hangzhou", "--InstanceId", "i-1", "--Force", "true"],
            &["ecs", "DeleteSecurityGroup", "--region", "cn-hangzhou", "--SecurityGroupId", "sg-1"],
        ]),
    ]
}

/// The Wave 2 hints' commands ([`wave_2_calls`]) run past the manifest's
/// own blocks, every word clears the proxied path guard (the cloud-init
/// goes as its text, never a file), and every flag each uses is one the
/// hint says ([`check_calls`]). Azure's hint says no dotted flag.
#[test]
fn the_wave_2_hints_run_past_their_own_blocks() {
    check_calls(&wave_2_calls(), true);
    // What the hints steer clear of stays refused.
    for (folder, call) in [
        ("aws", &["ec2", "run-instances", "--region", "us-east-1", "--profile", "other"][..]),
        ("aws", &["ec2", "import-key-pair", "--region", "us-east-1", "--key-name", "k", "--public-key-material", "fileb:///home/me/.ssh/id_ed25519.pub"][..]),
        ("aws", &["ec2-instance-connect", "ssh", "--instance-id", "i-1"][..]),
        ("aws", &["ssm", "start-session", "--target", "i-1"][..]),
        ("aws", &["lightsail", "create-key-pair", "--key-pair-name", "k"][..]),
        ("azure", &["vm", "create", "--resource-group", "g", "--name", "web", "--os-profile.secrets", "x"][..]),
        ("azure", &["network", "bastion", "ssh", "--name", "b"][..]),
        ("alibaba-cloud", &["configure", "set", "--region", "cn-hangzhou"][..]),
        ("alibaba-cloud", &["ecs", "RunInstances", "--config-path", "/tmp/x.json"][..]),
    ] {
        assert!(!runs(&load(folder), &strings(call)), "{folder}: {call:?} is refused");
    }
    let azure = load("azure").agent_hints.agent_managed_node.unwrap();
    let dotted = texts(&azure).iter().flat_map(|text| text.split_whitespace().map(|word| word.trim_end_matches(|c: char| !c.is_ascii_alphanumeric()).to_owned()).collect::<Vec<_>>()).find(|word| word.starts_with("--") && word.contains('.'));
    assert_eq!(dotted, None, "azure blocks dotted flags, so its hint says none");
    for (folder, flag) in [("aws", "--key-name pill-<project>"), ("azure", "--ssh-key-values '<hub_ssh_public_key>'"), ("alibaba-cloud", "--UserData <base64 of cloud-init.yaml>")] {
        let steps = load(folder).agent_hints.agent_managed_node.unwrap().provisioning_steps.join("\n");
        assert!(steps.contains(flag), "{folder}: the server is made with the project's key ({flag})");
    }
    let generated = load("azure").agent_hints.agent_managed_node.unwrap();
    assert!(texts(&generated).iter().any(|text| text.contains("Never --generate-ssh-keys")), "azure never has az make a key");
    // A file the agent wrote is never where a run reads it, and a proxied
    // run refuses a `file:` word: the hints pass the cloud-init's text.
    assert!(escapes_with("file://cloud-init.yaml", escape_options(&load("aws"))), "the control: a file word is refused");
    for (folder, flag) in [("aws", "--user-data '<cloud-init text>'"), ("azure", "--custom-data '<cloud-init text>'")] {
        let said = texts(&load(folder).agent_hints.agent_managed_node.unwrap()).join("\n");
        assert!(said.contains(flag) && !said.contains("file://") && !said.contains("<cloud-init.yaml>"), "{folder}: {flag}");
    }
    assert!(load("aws").runtime.proxy_allowed == Some(true), "AWS is proxied, so its words are held to the guard above");
    // Azure passes the project's key to each VM: az looks up
    // --ssh-key-name only in the VM's own group, which teardown deletes,
    // so no SSH key resource can serve the project's later VMs.
    let key_setup = generated.ssh_key_setup.as_deref().unwrap();
    assert!(key_setup.contains("az vm create --ssh-key-values '<hub_ssh_public_key>'"), "azure passes the key to the VM: {key_setup}");
    for said in texts(&generated) {
        assert!(!said.contains("sshkey create") && !said.contains("--ssh-key-name"), "azure makes no SSH key resource: {said}");
    }
    // Discovery stays under the run's output cap (Review 1 M2).
    let aws = texts(&load("aws").agent_hints.agent_managed_node.unwrap()).join("\n");
    assert!(aws.contains("describe-instance-types --region <region> --instance-types") && aws.contains("describe-vpcs") && aws.contains("describe-subnets"), "{aws}");
    assert!(texts(&generated).iter().any(|text| text.contains("az vm list-skus --location <location> --size Standard_B")), "azure narrows list-skus");
}

/// Proxmox (Review 1 P2-2c): no snippet reaches PVE storage and a fresh
/// guest has no `pill-node`, so the agent runs the attach answer's two
/// `runcmd` lines, install then join, through the guest agent.
#[test]
fn proxmox_runs_the_install_and_the_join_through_the_guest_agent() {
    let node = load("proxmox").agent_hints.agent_managed_node.unwrap();
    let steps = node.provisioning_steps.join("\n");
    assert_eq!(node.transports, vec![AgentNodeTransport::OutboundJoin]);
    assert!(steps.contains("agent=1") && steps.contains("qemu-guest-agent"), "{steps}");
    let attach = node.provisioning_steps.iter().position(|s| s.contains("agent_node_attach")).unwrap();
    let start = node.provisioning_steps.iter().position(|s| s.contains("pc vm start")).unwrap();
    let run = node.provisioning_steps.iter().position(|s| s.contains("pc vm agent exec")).unwrap();
    assert!(start < attach && attach < run, "started, then attached (its token is short-lived), then run: {steps}");
    let exec = &node.provisioning_steps[run];
    assert_eq!(exec.matches("pc vm agent exec <new-id> -- sh -c").count(), 2, "both lines: {exec}");
    assert!(exec.contains("install pill-node") && exec.contains("the join") && exec.find("install pill-node") < exec.find("the join"), "install, then join: {exec}");
    assert!(!steps.contains("cicustom") && steps.contains("A container (pc ct) has no guest agent"), "no snippet upload, no container path: {steps}");
}

/// The commands each AMN-1 public-cloud hint names, word for word, as the
/// pinned CLI takes them (`hcloud` 1.72.1, `doctl` 2.17.0, `vultr-cli`
/// 3.12.0).
fn amn_1_calls() -> Calls {
    let key = KEY;
    let cloud_init = cloud_init_text(key);
    let cloud_init = cloud_init.as_str();
    calls![
        ("hetzner-cloud", &[
            &["server-type", "list", "-o", "json"],
            &["image", "list", "--type", "system", "-o", "json"],
            &["location", "list", "-o", "json"],
            &["ssh-key", "list", "-o", "json"],
            &["ssh-key", "create", "--name", "pill-shop", "--public-key", key, "--label", "pill-managed=true"],
            &["firewall", "create", "--name", "pill-node-web"],
            &["firewall", "add-rule", "pill-node-web", "--direction", "in", "--protocol", "tcp", "--port", "22", "--source-ips", "203.0.113.1/32"],
            &["server", "create", "--name", "web", "--type", "cx22", "--image", "ubuntu-24.04", "--location", "fsn1", "--ssh-key", "pill-shop", "--firewall", "pill-node-web", "--label", "pill-managed=true", "-o", "json"],
            &["server", "describe", "web", "-o", "json"],
            &["server", "delete", "web"],
            &["firewall", "delete", "pill-node-web"],
        ]),
        ("digitalocean", &[
            &["compute", "size", "list", "-o", "json"],
            &["compute", "image", "list-distribution", "-o", "json"],
            &["compute", "region", "list", "-o", "json"],
            &["compute", "ssh-key", "list", "-o", "json"],
            &["compute", "ssh-key", "create", "pill-shop", "--public-key", key, "-o", "json"],
            &["compute", "firewall", "create", "--name", "pill-node-web", "--tag-names", "pill-managed", "--inbound-rules", "protocol:tcp,ports:22,address:203.0.113.1/32"],
            &["compute", "droplet", "create", "web", "--size", "s-1vcpu-1gb", "--image", "ubuntu-24-04-x64", "--region", "nyc1", "--ssh-keys", "3b:16:bf:e4:8b:00:8b:b8:59:8c:a9:d3:f0:19:45:fa", "--user-data", cloud_init, "--tag-names", "pill-managed", "--wait", "-o", "json"],
            &["compute", "droplet", "get", "123456", "-o", "json"],
            &["compute", "droplet", "delete", "123456", "--force"],
            &["compute", "firewall", "delete", "fw-1", "--force"],
        ]),
        ("vultr", &[
            &["plans", "list", "-o", "json"],
            &["os", "list", "-o", "json"],
            &["regions", "list", "-o", "json"],
            &["ssh-key", "list", "-o", "json"],
            &["ssh-key", "create", "--name", "pill-shop", "--key", key, "-o", "json"],
            &["firewall", "group", "create", "--description", "pill-node-web", "-o", "json"],
            &["firewall", "rule", "create", "grp-1", "--protocol", "tcp", "--port", "22", "--ip-type", "v4", "--subnet", "203.0.113.1", "--size", "32"],
            &["instance", "create", "--region", "ewr", "--plan", "vc2-1c-1gb", "--os", "2284", "--label", "web", "--host", "web", "--ssh-keys", "key-1", "--userdata", cloud_init, "--tags", "pill-managed", "--firewall-group", "grp-1", "-o", "json"],
            &["instance", "get", "inst-1", "-o", "json"],
            &["instance", "delete", "inst-1"],
            &["firewall", "group", "delete", "grp-1"],
        ]),
    ]
}

/// The AMN-1 public-cloud hints' commands ([`amn_1_calls`]), as the Wave 2
/// hints above: every one runs past the manifest's own blocks, every word
/// clears the proxied path guard, and every flag it uses is one the hint
/// says ([`check_calls`]). The cloud-init goes as its text
/// (`--user-data`, `--userdata`), never a file a run cannot read; Hetzner,
/// whose `server create` reads user data from a file or stdin alone, makes
/// its server with the project's key and no cloud-init, and offers
/// `ssh_tunnel` alone (Review 1 P2-2, #26186).
#[test]
fn the_amn_1_hints_pass_their_cloud_init_as_text() {
    let calls = amn_1_calls();
    check_calls(&calls, false);
    for (folder, _) in &calls {
        // The cloud-init is the text itself, never a file name.
        let said = texts(&load(folder).agent_hints.agent_managed_node.unwrap()).join("\n");
        assert!(!said.contains("<cloud-init.yaml>") && !said.contains("-file") && !said.contains("file://"), "{folder}: {said}");
    }
    for (folder, flag) in [("digitalocean", "--user-data '<cloud-init text>'"), ("vultr", "--userdata '<cloud-init text>'")] {
        let node = load(folder).agent_hints.agent_managed_node.unwrap();
        assert_eq!(node.cloud_init_flag.as_deref(), Some(flag.split(' ').next().unwrap()), "{folder}");
        assert!(node.provisioning_steps.iter().any(|step| step.contains(flag)), "{folder}: {flag}");
        assert!(node.transports.contains(&AgentNodeTransport::OutboundJoin), "{folder}: its cloud-init can carry the join");
    }
    // Vultr base64-encodes the plain text itself: the hint never asks the
    // agent to.
    let vultr = texts(&load("vultr").agent_hints.agent_managed_node.unwrap()).join("\n");
    assert!(vultr.contains("plain text") && !vultr.contains("<base64 of cloud-init"), "{vultr}");
    // Hetzner: the key alone at creation, no cloud-init, no outbound_join.
    let hetzner = load("hetzner-cloud").agent_hints.agent_managed_node.unwrap();
    let create = hetzner.provisioning_steps.iter().find(|step| step.contains("hcloud server create")).unwrap();
    assert!(create.contains("--ssh-key <project key name or id>") && !create.contains("--user-data") && create.contains("outbound_join is not offered"), "{create}");
    assert!(!texts(&hetzner).join("\n").contains("cloud-init has finished"), "nothing waits on a cloud-init it never gets");
    // No hint's cloud-init flag reads a file.
    for (folder, _, node) in carrying() {
        if let Some(flag) = &node.cloud_init_flag {
            assert!(!flag.to_lowercase().contains("file"), "{folder}: {flag} reads a file a run never has");
        }
    }
}

/// The commands each AMN-3 and AMN-4 hint names, word for word, with the
/// subcommands and flags the hint writes for its pinned CLI (`linode-cli`
/// 5.70.0, `hostinger` 11.2.1, `pc` 0.16.1, `cntb` 1.7): Proxmox runs the
/// attach answer's two `runcmd` commands through the guest agent,
/// Hostinger stores them as its post-install script and confirms each
/// call that prompts with `--yes` (a run has no TTY), and each passes
/// JSON, keys and cloud-init as the text itself, never a file
/// (`@setup.json`) or a path a proxied run refuses (`/cluster/nextid`).
fn amn_3_and_4_calls() -> Calls {
    let key = KEY;
    let cloud_init = cloud_init_text(key);
    let cloud_init = cloud_init.as_str();
    let [install, join] = runcmd();
    let (install, join) = (install.as_str(), join.as_str());
    let script = format!("#!/bin/sh\n{install}\n{join}\n");
    let script = script.as_str();
    let setup = format!(r#"{{"data_center_id":19,"template_id":1130,"hostname":"web","ssh_keys":["{key}"],"post_install_script_id":6324}}"#);
    let setup = setup.as_str();
    let linode_rules = r#"[{"protocol":"TCP","ports":"22","addresses":{"ipv4":["203.0.113.1/32"]},"action":"ACCEPT"}]"#;
    let contabo_rules = r#"{"inbound":[{"protocol":"tcp","destPorts":["22"],"srcCidr":{"ipv4":["203.0.113.1/32"]},"action":"accept","status":"active"}]}"#;
    calls![
        ("linode", &[
            &["linodes", "types", "--json"],
            &["images", "list", "--json"],
            &["regions", "list", "--json"],
            &["firewalls", "create", "--label", "pill-node-web", "--rules.inbound_policy", "DROP", "--rules.outbound_policy", "ACCEPT", "--rules.inbound", linode_rules, "--json"],
            &["linodes", "create", "--label", "web", "--region", "us-east", "--type", "g6-nanode-1", "--image", "linode/ubuntu24.04", "--authorized_keys", key, "--root_pass", "Xq7vR2mK9pL4sT8wN3bY6cZ1dF5gH0jA", "--metadata.user_data", "I2Nsb3VkLWNvbmZpZwo=", "--tags", "pill-managed", "--firewall_id", "456", "--json"],
            &["linodes", "view", "123", "--json"],
            &["linodes", "delete", "123"],
            &["firewalls", "delete", "456"],
        ]),
        ("hostinger", &[
            &["vps", "virtual-machines", "list", "--format", "json"],
            &["billing", "catalog", "list"],
            &["vps", "virtual-machines", "purchase", "--item-id", "hostingercom-vps-kvm2-usd-1m", "--setup", setup, "--yes"],
            &["vps", "templates", "list", "--format", "json"],
            &["vps", "data-centers", "list", "--format", "json"],
            &["vps", "post-install-scripts", "create", "--name", "pill-node-web", "--content", script],
            &["vps", "public-keys", "list", "--format", "json"],
            &["vps", "public-keys", "create", "--name", "pill-shop", "--key", key],
            &["vps", "virtual-machines", "setup", "1268054", "--data-center-id", "19", "--template-id", "1130", "--hostname", "web", "--ssh-keys", key, "--post-install-script-id", "6324"],
            &["vps", "virtual-machines", "get", "1268054", "--format", "json"],
            &["vps", "firewall", "create", "--name", "pill-node-web"],
            &["vps", "firewall", "create-rule", "77", "--protocol", "SSH", "--port", "22", "--source", "custom", "--source-detail", "203.0.113.1"],
            &["vps", "firewall", "activate", "77", "1268054"],
            &["vps", "virtual-machines", "stop", "1268054", "--yes"],
            &["billing", "subscriptions", "disable-auto-renewal", "sub-1", "--yes"],
            &["vps", "post-install-scripts", "delete", "6324", "--yes"],
            &["vps", "firewall", "delete", "77", "--yes"],
        ]),
        ("proxmox", &[
            &["vm", "list", "-o", "json"],
            &["api", "GET", "cluster/nextid", "-o", "json"],
            &["vm", "clone", "9000", "120", "--name", "web", "--full", "--wait"],
            &["vm", "config", "120", "--set", "ciuser=pill", "--set", "ipconfig0=ip=dhcp", "--set", "agent=1", "--set", "tags=pill-managed"],
            &["vm", "start", "120", "--wait"],
            &["vm", "agent", "network", "120", "-o", "json"],
            &["vm", "agent", "exec", "120", "--", "sh", "-c", install],
            &["vm", "agent", "exec", "120", "--", "sh", "-c", join],
            &["firewall", "rule", "add", "--vmid", "120", "--set", "type=in", "--set", "action=ACCEPT", "--set", "proto=tcp", "--set", "dport=8080"],
            &["vm", "snapshot", "create", "120", "before-upgrade"],
            &["vm", "stop", "120", "--yes", "--wait"],
            &["vm", "delete", "120", "--yes", "--purge", "--wait"],
        ]),
        ("contabo", &[
            &["get", "images", "-o", "json"],
            &["get", "secrets", "--type", "ssh", "--name", "pill-shop", "-o", "json"],
            &["create", "secret", "--name", "pill-shop", "--type", "ssh", "--value", key],
            &["create", "firewall", "--name", "pill-node-web", "--status", "active", "--rules", contabo_rules],
            &["create", "instance", "--imageId", "afecbb85-e2fc-46f0-9684-b46b1faf00bb", "--productId", "V45", "--region", "EU", "--period", "1", "--displayName", "pill-node-web", "--defaultUser", "root", "--sshKeys", "123", "--userData", cloud_init],
            &["assign", "firewall", "fw-1", "12345"],
            &["get", "instance", "12345", "-o", "json"],
            &["update", "firewall-rules", "fw-1", "--rules", contabo_rules],
            &["cancel", "instance", "12345"],
            &["delete", "firewall", "fw-1"],
        ]),
    ]
}

/// The AMN-3 and AMN-4 hints' commands ([`amn_3_and_4_calls`]), as the
/// Wave 2 and AMN-1 hints above ([`check_calls`]); none names a file a run
/// cannot read or a word that starts on the host.
#[test]
fn the_amn_3_and_4_hints_run_past_their_own_blocks() {
    let calls = amn_3_and_4_calls();
    check_calls(&calls, false);
    // No word of theirs starts on the host (Alibaba Cloud's prose names
    // `/root/.ssh/authorized_keys`, so this one is theirs alone).
    for (folder, _) in &calls {
        let said = texts(&load(folder).agent_hints.agent_managed_node.unwrap()).join("\n");
        assert!(!said.contains(" /"), "{folder}: {said}");
    }
    // Hostinger: every call that asks to confirm at 11.2.1
    // (`utils.Confirm`) passes `--yes`, as a run has no TTY.
    let hostinger = load("hostinger").agent_hints.agent_managed_node.unwrap();
    assert!(hostinger.provisioning_steps.iter().any(|step| step.contains("virtual-machines purchase") && step.contains("--setup '<setup JSON>' --yes")), "the purchase confirms: {:?}", hostinger.provisioning_steps);
    let teardown = hostinger.teardown_command.as_deref().unwrap();
    for prompts in ["vps virtual-machines stop", "billing subscriptions disable-auto-renewal", "vps post-install-scripts delete", "vps firewall delete"] {
        let call = teardown.split("hostinger ").find(|call| call.starts_with(prompts)).unwrap_or_else(|| panic!("teardown runs {prompts}: {teardown}"));
        assert!(call.contains(" --yes"), "{prompts} confirms: {teardown}");
    }
}

/// Any integration can be called from another node or a sandbox through
/// the hub (`RuntimeSpec::proxy_allowed`, #26009), whatever its manifest's
/// `proxy_allowed` says, so every built-in carrying a hint has its commands
/// run word for word through the proxied path guard above: the tables'
/// folders are exactly the carriers.
#[test]
fn every_carrier_has_its_hint_words_checked() {
    let tables = [wave_2_calls(), amn_1_calls(), amn_3_and_4_calls()];
    for (folder, calls) in tables.iter().flatten() {
        assert!(!calls.is_empty() && calls.iter().all(|argv| !argv.is_empty()), "{folder}: its table runs its commands");
    }
    let checked: BTreeSet<&str> = tables.iter().flatten().map(|(folder, _)| *folder).collect();
    let carriers: BTreeSet<String> = carrying().into_iter().map(|(folder, _, _)| folder).collect();
    assert_eq!(checked, carriers.iter().map(String::as_str).collect::<BTreeSet<&str>>(), "a carrier's commands are checked word for word, and every table names a carrier");
    assert_eq!(checked.len(), CLOUD.len(), "every cloud built-in carries a hint");
    // No carrier's hint names a file a run cannot read: a cloud-init file,
    // an `@file` argument or a `file://` address.
    for (folder, _, node) in carrying() {
        let said = texts(&node).join("\n");
        assert!(!said.contains("<cloud-init.yaml") && !said.contains(" @") && !said.contains("file://"), "{folder}: {said}");
    }
}
