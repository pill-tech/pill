//! Wave AMN-1b (`waves/active` #20904, wiki
//! `architecture/agent-managed-cloud-nodes`): `profiles.secret_config_file`
//! as the Rust validator reads and renders it, and Contabo (`dev.pill.contabo`,
//! `cntb`), the built-in that reads its credentials from a config file alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, SecretConfigSource};
use pill_plugin::runner::{check_blocked_flags, check_blocked_subcommands};
use pill_proto::integrations_exec::{secret_config_spec_check, SecretConfigFileSpec, SecretConfigFormat, SecretConfigValue};
use serde_json::{json, Value};

fn pill_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn contabo_raw() -> Value {
    let path = pill_dir().join("plugins/integrations/contabo/pill-plugin.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn contabo() -> IntegrationManifest {
    IntegrationManifest::from_value(contabo_raw()).unwrap()
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

/// What the validator says of Contabo with `change` made: read, then checked
/// as a package pill ships.
fn verdict(change: impl Fn(&mut Value)) -> Result<(), String> {
    let mut raw = contabo_raw();
    change(&mut raw);
    IntegrationManifest::from_value(raw)?.check(None, true).map_err(|wrong| wrong.join("; "))
}

fn refused(change: impl Fn(&mut Value), why: &str) {
    let said = verdict(change).expect_err(why);
    assert!(said.contains(why), "{why}: {said}");
}

#[test]
fn contabo_validates_and_names_its_file() {
    let manifest = contabo();
    assert_eq!(manifest.check(Some(&pill_dir().join("plugins/integrations/contabo")), true), Ok(()));
    assert_eq!((manifest.id.as_str(), manifest.name.as_str(), manifest.binary_name.as_deref()), ("dev.pill.contabo", "Contabo", Some("cntb")));
    assert_eq!(manifest.aliases, strings(&["cntb"]));
    let install = manifest.install.as_ref().unwrap();
    assert!(install.no_auto_update);
    let config = manifest.profiles.as_ref().and_then(|profiles| profiles.secret_config_file.as_ref()).expect("a secret config file");
    assert_eq!((config.flag.as_str(), config.format), ("--config", SecretConfigFormat::Yaml));
    assert_eq!(config.entries.get("oauth2-client-secret"), Some(&SecretConfigSource::Secret("client_secret".into())));
    assert_eq!(config.entries.get("oauth2-clientid"), Some(&SecretConfigSource::Field("client_id".into())));
    assert_eq!(manifest.secret_config_secret_envs(), BTreeSet::from(["CNTB_OAUTH2_CLIENT_SECRET".to_owned(), "CNTB_OAUTH2_PASSWORD".to_owned()]));
    assert!(manifest.runtime.proxy_allowed.is_none(), "kept to the owner's switch");
    assert!(manifest.profiles.as_ref().unwrap().isolate_home, "cntb's ~/.cache/cntb/token is each profile's own on macOS too");
    assert_eq!(manifest.permissions.network, strings(&["api.contabo.com", "auth.contabo.com"]));
    // Its fields reach cntb through the file alone, never a variable.
    let way = manifest.way(None).unwrap();
    assert!(way.fields.iter().all(|field| field.env.is_none()));
}

/// The hub's plan of the file: each secret by its variable alone, each
/// field by the profile's own value; a field with no value yet left out,
/// and nothing at all from another manifest.
#[test]
fn the_file_is_rendered_from_names_and_the_profiles_own_values() {
    let manifest = contabo();
    let spec = manifest.render_secret_config_file(None, &fields(&[("client_id", "INT-1234567"), ("api_user", "ops@example.com")])).unwrap().expect("a file");
    let want = SecretConfigFileSpec {
        flag: "--config".into(),
        format: SecretConfigFormat::Yaml,
        entries: [
            ("oauth2-client-secret".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_CLIENT_SECRET".into())),
            ("oauth2-clientid".to_owned(), SecretConfigValue::Literal("INT-1234567".into())),
            ("oauth2-password".to_owned(), SecretConfigValue::SecretEnv("CNTB_OAUTH2_PASSWORD".into())),
            ("oauth2-user".to_owned(), SecretConfigValue::Literal("ops@example.com".into())),
        ]
        .into(),
    };
    assert_eq!(spec, want);
    let secret_envs: Vec<String> = manifest.secret_envs().into_iter().collect();
    assert_eq!(secret_config_spec_check(&spec, &secret_envs, &[]), Ok(()), "the node takes what the hub plans");
    // Before the member has typed anything: the secrets alone.
    let bare = manifest.render_secret_config_file(None, &BTreeMap::new()).unwrap().unwrap();
    assert_eq!(bare.entries.len(), 2);
    assert!(bare.entries.values().all(|value| matches!(value, SecretConfigValue::SecretEnv(_))));
    // A value that could split a line is refused, never written.
    assert!(manifest.render_secret_config_file(None, &fields(&[("client_id", "a\nb")])).is_err());
    // A manifest that names none has none.
    let mut plain = contabo_raw();
    plain["profiles"].as_object_mut().unwrap().remove("secret_config_file");
    let plain = IntegrationManifest::from_value(plain).unwrap();
    assert_eq!(plain.render_secret_config_file(None, &BTreeMap::new()), Ok(None));
    assert!(plain.secret_config_secret_envs().is_empty());
}

/// A way in that keeps none of the file's secrets refuses the run: it is
/// never run without its file.
#[test]
fn a_way_in_with_none_of_its_secrets_fails_closed() {
    let mut raw = contabo_raw();
    let auth = raw["auth"].take();
    let mut contabo_way = auth.clone();
    contabo_way["id"] = json!("contabo");
    contabo_way["name"] = json!("Contabo");
    let mut other = json!({ "id": "other", "name": "Other", "flow": "api_key_guided", "secrets": [{ "name": "token", "env": "CNTB_OTHER_TOKEN", "label": "Token" }], "test_args": ["get", "instances"] });
    other["fields"] = auth["fields"].clone();
    raw["auth"] = json!({ "providers": [contabo_way, other] });
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    assert!(manifest.render_secret_config_file(Some("contabo"), &BTreeMap::new()).unwrap().is_some());
    let why = manifest.render_secret_config_file(Some("other"), &BTreeMap::new()).unwrap_err();
    assert!(why.contains("keeps none of its secrets"), "{why}");
    assert!(manifest.render_secret_config_file(None, &BTreeMap::new()).is_err(), "no way named of two");
}

#[test]
fn the_validator_refuses_each_bad_file_for_its_own_reason() {
    fn file(m: &mut Value) -> &mut Value {
        &mut m["profiles"]["secret_config_file"]
    }
    refused(|m| m["runtime"]["blocked_flags"].as_array_mut().unwrap().retain(|entry| entry["flag"] != "--config"), "not in runtime.blocked_flags");
    refused(
        |m| {
            m["runtime"]["blocked_flags"].as_array_mut().unwrap().retain(|entry| entry["flag"] != "--config");
            m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "--config", "subcommand": ["get"] }));
        },
        "not in runtime.blocked_flags for every subcommand",
    );
    refused(
        |m| {
            m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
            for entry in m["runtime"]["blocked_flags"].as_array_mut().unwrap() {
                if entry["flag"] == "--config" {
                    entry["tier"] = json!("read_only");
                }
            }
        },
        "for every subcommand and level",
    );
    refused(|m| file(m)["flag"] = json!("--config/x"), "is not a flag");
    refused(|m| file(m)["flag"] = json!("-cc"), "not a config file flag");
    refused(
        |m| {
            m["profiles"]["isolation"] = json!("config_dir_flag");
            m["profiles"]["config_dir_flag"] = json!("--config=");
        },
        "is profiles.config_dir_flag too",
    );
    refused(
        |m| {
            m["profiles"]["isolation"] = json!("profile_flag");
            m["profiles"]["profile_flag"] = json!("--config");
        },
        "is profiles.profile_flag too",
    );
    refused(|m| m["profiles"]["arg_bindings"] = json!([{ "subcommand": ["get", "instances"], "flag": "--config", "field": "client_id" }]), "a profiles.arg_bindings flag too");
    refused(|m| m["runtime"]["args"] = json!(["--CONFIG=/etc/cntb.yaml"]), "passed by runtime.args too");
    refused(|m| file(m)["entries"] = json!({}), "1 to 32");
    refused(
        |m| {
            let many: serde_json::Map<String, Value> = (0..33).map(|i| (format!("k{i}"), json!({ "secret": "client_secret" }))).collect();
            file(m)["entries"] = Value::Object(many);
        },
        "1 to 32",
    );
    refused(|m| file(m)["entries"]["oauth2.password"] = json!({ "secret": "api_password" }), "not a config file key");
    refused(|m| file(m)["entries"]["OAUTH2-USER"] = json!({ "field": "api_user" }), "another key in another case");
    refused(|m| file(m)["entries"] = json!({ "oauth2-user": { "field": "api_user" } }), "names no secret");
    refused(|m| file(m)["entries"]["x"] = json!({ "secret": "token" }), "is not one of auth.secrets");
    refused(|m| file(m)["entries"]["x"] = json!({ "secret": "Client_Secret" }), "is not snake_case");
    refused(
        |m| {
            m["auth"]["secrets"][1]["kind"] = json!("file");
        },
        "is kept as a file",
    );
    refused(|m| file(m)["entries"]["x"] = json!({ "field": "region" }), "is no field, port or preset");
    refused(|m| file(m)["entries"]["x"] = json!({ "field": "client_secret" }), "is a secret: name it as secret");
    // Step 4 (Review 1 M1): the owner's own steps never pass the flag, the
    // tool keeping the last value it is given.
    for (list, words) in [("test_args", json!(["get", "instances", "--config", "/tmp/x.yaml"])), ("login_args", json!(["--CONFIG=/tmp/x.yaml", "get", "instances"])), ("logout_args", json!(["get", "--", "--config", "x"])), ("test_cleanup_args", json!(["get", "instances", "--config=x"]))] {
        refused(|m| m["auth"][list] = words.clone(), &format!("is passed by auth.{list} too"));
    }
    // By another spelling too where the run folds its flags' names, as the
    // node holds it; left off, the exact name alone (R2-Note 1).
    let unlock = |m: &mut Value, words: Value, folds: bool| {
        m["auth"]["flow"] = json!("session_vault");
        m["auth"]["vault"] = json!({ "unlock_args": words, "session_env": "CNTB_SESSION" });
        if folds {
            m["runtime"]["normalize_blocked_flags"] = json!(true);
        }
    };
    let unlocked = "is passed by auth.vault.unlock_args too";
    for words in [json!(["unlock", "--config", "/tmp/x.yaml"]), json!(["unlock", "--config=x"]), json!(["--CONFIG", "x", "unlock"])] {
        refused(|m| unlock(m, words.clone(), false), unlocked);
    }
    for words in [json!(["unlock", "--con_fig", "x"]), json!(["unlock", "--Con.Fig=x"])] {
        refused(|m| unlock(m, words.clone(), true), unlocked);
        assert!(!verdict(|m| unlock(m, words.clone(), false)).err().unwrap_or_default().contains(unlocked), "not folded: another flag");
    }
    for folds in [false, true] {
        assert!(!verdict(|m| unlock(m, json!(["unlock", "--raw", "--config-dir", "x"]), folds)).err().unwrap_or_default().contains("profiles.secret_config_file"), "a longer flag is its own");
    }
    let folded = |m: &mut Value| m["runtime"]["normalize_blocked_flags"] = json!(true);
    refused(
        |m| {
            folded(m);
            m["auth"]["test_args"] = json!(["get", "instances", "--con_fig=x"]);
        },
        "is passed by auth.test_args too",
    );
    refused(
        |m| {
            folded(m);
            m["runtime"]["args"] = json!(["--con_fig=/etc/cntb.yaml"]);
        },
        "passed by runtime.args too",
    );
    assert_eq!(verdict(folded), Ok(()), "Contabo's own words pass it by no spelling");
    // A secret kept as a file under any way in, never hidden behind a text
    // one of the same name under another.
    refused(
        |m| {
            let auth = m["auth"].take();
            let mut text = auth.clone();
            text["id"] = json!("text");
            text["name"] = json!("Text");
            let mut filed = auth.clone();
            filed["id"] = json!("filed");
            filed["name"] = json!("Filed");
            filed["secrets"][1]["kind"] = json!("file");
            m["auth"] = json!({ "providers": [text, filed] });
        },
        "is kept as a file",
    );
    // Read as JSON first: an unknown key, or a source of two kinds.
    assert!(verdict(|m| file(m)["path"] = json!("x")).is_err());
    assert!(verdict(|m| file(m)["entries"]["oauth2-password"] = json!({ "secret": "api_password", "field": "api_user" })).is_err());
    assert!(verdict(|m| file(m)["entries"]["oauth2-password"] = json!({ "env": "CNTB_OAUTH2_PASSWORD" })).is_err());
    // Step 4 (Minor 1): every flag is read as the node reads the run's own
    // words: a short one anywhere in a cluster, a name cut at `:`.
    let short = |m: &mut Value| {
        file(m)["flag"] = json!("-c");
        m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "-c" }));
    };
    assert_eq!(verdict(short), Ok(()), "a short flag of its own");
    for (isolation, field, flag) in [("config_dir_flag", "config_dir_flag", "-config-dir"), ("config_dir_flag", "config_dir_flag", "-c="), ("profile_flag", "profile_flag", "-xc")] {
        refused(
            |m| {
                short(m);
                m["profiles"]["isolation"] = json!(isolation);
                m["profiles"][field] = json!(flag);
            },
            &format!("flag -c is profiles.{field} too ({flag})"),
        );
    }
    let bind = |m: &mut Value, flag: &str| m["profiles"]["arg_bindings"] = json!([{ "subcommand": ["get", "instances"], "flag": flag, "field": "client_id" }]);
    refused(
        |m| {
            short(m);
            bind(m, "-xc");
        },
        "flag -c is a profiles.arg_bindings flag too (-xc)",
    );
    refused(|m| bind(m, "--config:x"), "flag --config is a profiles.arg_bindings flag too (--config:x)");
    // One that holds no `c`, a double-dash one, and a longer name are not it.
    for flag in ["-x", "--config-dir", "-C"] {
        let said = verdict(|m| {
            short(m);
            m["profiles"]["isolation"] = json!("config_dir_flag");
            m["profiles"]["config_dir_flag"] = json!(flag);
        });
        assert_eq!(said, Ok(()), "{flag}");
    }
    assert!(!verdict(|m| bind(m, "--config-dir")).err().unwrap_or_default().contains("profiles.secret_config_file"));
    // Step 4 (Minor 2): a level's own pins, which the hub puts before a
    // caller's words.
    let pin = |m: &mut Value, word: &str| m["runtime"]["tier_runtime"] = json!({ "standard": { "args": [word] } });
    let pinned = "is passed by runtime.tier_runtime.standard.args too";
    refused(|m| pin(m, "--config=x"), pinned);
    refused(|m| pin(m, "--CONFIG"), pinned);
    refused(
        |m| {
            folded(m);
            pin(m, "--con-fig=x");
        },
        pinned,
    );
    assert_eq!(verdict(|m| pin(m, "--con-fig=x")), Ok(()), "not folded: another flag");
    assert_eq!(verdict(|m| pin(m, "--config-dir=x")), Ok(()), "a longer flag is its own");
    // A stdio MCP server is handed to its machine unchecked (M7).
    refused(|m| m["runtime"]["mode"] = json!("stdio_mcp"), "profiles.secret_config_file is for a cli");
    // A remote MCP server runs no program.
    let remote = json!({
        "spec": 1, "id": "dev.example.remote", "name": "Remote", "version": "1.0.0", "kind": "integration", "publisher": "Example", "icon": "icon.svg",
        "category": "files_documents", "tier": "custom", "license": "MIT",
        "runtime": { "mode": "remote_mcp", "remote_mcp_url": "https://mcp.example.com/mcp", "os_support": ["macos", "linux"], "execution_locality": "hub_direct", "blocked_flags": [{ "flag": "--config" }] },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "secret_config_file": { "flag": "--config", "entries": { "token": { "secret": "token" } } } },
        "auth": { "flow": "api_key_guided", "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token" }] },
        "agent_hints": { "summary_line": "Example's hosted MCP server." }
    });
    let said = IntegrationManifest::from_value(remote).map(|manifest| manifest.check(None, false).map_err(|wrong| wrong.join("; "))).unwrap().unwrap_err();
    assert!(said.contains("a remote MCP server runs no program to give a file to"), "{said}");
}

/// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: `profiles.isolate_home` is a `cli`'s
/// alone, and never beside what macOS finds from the person's own `HOME`;
/// left out, it is off and never written back.
#[test]
fn isolate_home_is_refused_beside_what_needs_the_persons_own_home() {
    let said = "profiles.isolate_home";
    assert_eq!(verdict(|_| {}), Ok(()), "Contabo as shipped");
    refused(|m| m["runtime"]["mode"] = json!("stdio_mcp"), "profiles.isolate_home is for a cli");
    refused(|m| m["runtime"]["mode"] = json!("remote_mcp"), "profiles.isolate_home is for a cli");
    refused(
        |m| {
            m["profiles"]["isolation"] = json!("keychain_namespace");
            m["profiles"]["profile_env_var"] = json!("CNTB_PROFILE");
        },
        "profiles.isolate_home and profiles.isolation keychain_namespace",
    );
    refused(
        |m| {
            m["profiles"]["config_dir_scope"] = json!("per_machine");
            m["runtime"]["per_machine"] = json!(true);
        },
        "profiles.isolate_home and profiles.config_dir_scope per_machine",
    );
    refused(
        |m| {
            m["runtime"]["execution_locality"] = json!("macos_node_only");
            m["runtime"]["os_support"] = json!(["macos"]);
        },
        "profiles.isolate_home and runtime.execution_locality macos_node_only",
    );
    refused(|m| m["permissions"]["os_permissions"] = json!(["automation"]), "profiles.isolate_home and permissions.os_permissions");
    refused(|m| m["auth"]["os_permissions"] = json!(["contacts"]), "profiles.isolate_home and auth.os_permissions");
    // Any of several ways in.
    refused(
        |m| {
            let auth = m["auth"].take();
            let (mut plain, mut asks) = (auth.clone(), auth);
            plain["id"] = json!("plain");
            plain["name"] = json!("Plain");
            asks["id"] = json!("asks");
            asks["name"] = json!("Asks");
            asks["os_permissions"] = json!(["reminders"]);
            m["auth"] = json!({ "providers": [plain, asks] });
        },
        ".os_permissions: what macOS permits is found from the person's own HOME",
    );
    // Each of those is a manifest's to have without it.
    for off in [json!(false), Value::Null] {
        let why = verdict(|m| {
            let profiles = m["profiles"].as_object_mut().unwrap();
            profiles.remove("isolate_home");
            if off.is_boolean() {
                profiles.insert("isolate_home".into(), off.clone());
            }
            m["permissions"]["os_permissions"] = json!(["automation"]);
            m["profiles"]["isolation"] = json!("keychain_namespace");
            m["profiles"]["profile_env_var"] = json!("CNTB_PROFILE");
        });
        assert!(!why.err().unwrap_or_default().contains(said), "{off}");
    }
    let mut raw = contabo_raw();
    raw["profiles"].as_object_mut().unwrap().remove("isolate_home");
    let plain = IntegrationManifest::from_value(raw).unwrap();
    assert!(!plain.profiles.as_ref().unwrap().isolate_home && !plain.profile_spec().isolate_home);
    assert!(serde_json::to_value(plain.profiles.as_ref().unwrap()).unwrap().get("isolate_home").is_none(), "left out when off");
    assert!(verdict(|m| m["profiles"]["isolate_home"] = json!("yes")).is_err());
}

/// What a caller may never pass to cntb, as the audit names it, and what
/// agents run every day.
#[test]
fn contabo_refuses_what_its_audit_names_and_runs_the_rest() {
    let manifest = contabo();
    for call in [
        &["--config", "/tmp/other.yaml", "get", "instances"][..],
        &["get", "instances", "--config=/tmp/other.yaml"],
        &["--api", "https://evil.example", "get", "instances"],
        &["get", "instances", "--oauth2-tokenurl=https://evil.example/token"],
        &["--oauth2-clientid", "x", "get", "instances"],
        &["--oauth2-client-secret=x", "get", "instances"],
        &["--oauth2-user", "x", "get", "instances"],
        &["--oauth2-password", "x", "get", "instances"],
        &["--debug", "debug", "get", "instances"],
        &["get", "instances", "--debug=trace"],
        &["-d", "trace", "get", "instances"],
        &["get", "instances", "-dtrace"],
        &["config", "set-credentials"],
        &["config", "set-debug-level", "--debug", "trace"],
        &["completion", "bash"],
        &["edit", "instance", "12345"],
        &["edit", "secret", "21"],
        // Step 4 (Review 1 P1-1, P2-1): a rotated client secret, S3 keys,
        // and files read or written on this machine.
        &["generateSecret", "user"],
        &["-o", "json", "generatesecret", "user"],
        &["get", "user-credentials", "--userId", "u1", "--storageId", "s1"],
        &["regenerate", "user-credentials", "u1"],
        &["get", "object", "--storageId", "s1", "--bucket", "b", "--path", "x"],
        &["create", "object", "--storageId", "s1", "--bucket", "b", "--path", "/etc"],
        &["--output", "json", "create", "object", "--path", "/Users/me/.ssh"],
    ] {
        let argv = strings(call);
        assert!(check_blocked_subcommands(&manifest, &argv).is_err() || check_blocked_flags(&manifest, &argv).is_err(), "{argv:?} is refused");
    }
    for call in [
        &["get", "instances", "-o", "json"][..],
        &["get", "instance", "12345", "-o", "json"],
        &["get", "images", "-o", "json"],
        &["create", "secret", "--name", "pill-node-web", "--type", "ssh", "--value", "ssh-ed25519 AAAA pill-node-web"],
        &["create", "instance", "--imageId", "afecbb85-e2fc-46f0-9684-b46b1faf00bb", "--productId", "V45", "--region", "EU", "--period", "1", "--displayName", "pill-node-web", "--defaultUser", "root", "--sshKeys", "123", "--userData", "#cloud-config\\npackages: [git]"],
        &["create", "firewall", "--name", "pill-node-web", "--status", "active", "--rules", "{\"inbound\":[]}"],
        &["assign", "firewall", "6bf66896-76db-4e32-9631-a77d3dc1c7f3", "12345"],
        &["cancel", "instance", "12345"],
        &["delete", "secret", "21"],
        &["update", "firewall-rules", "6bf66896", "--rules", "{\"inbound\":[]}"],
        &["get", "objects", "--storageId", "s1", "--bucket", "b"],
        &["get", "buckets", "--storageId", "s1"],
        &["get", "users"],
        &["resetPassword", "user", "u1"],
    ] {
        let argv = strings(call);
        assert!(check_blocked_subcommands(&manifest, &argv).is_ok() && check_blocked_flags(&manifest, &argv).is_ok(), "{argv:?} runs");
    }
    // Its own sign-in check, the hint's quick examples and every step's
    // command pass too.
    let test_args = manifest.way(None).unwrap().test_args.to_vec();
    assert!(check_blocked_flags(&manifest, &test_args).is_ok() && check_blocked_subcommands(&manifest, &test_args).is_ok());
}
