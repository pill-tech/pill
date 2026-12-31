//! `itm_01MA5TKEHPPHYTZ38Y4XRV0RAG`: `profiles.pinned_config_file` as the Rust
//! validator reads it, and Conftest (`dev.pill.conftest`), the built-in that
//! is always given an empty config file so a repository's own `conftest.toml`
//! never makes it fetch and run a remote policy.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, PINNED_CONFIG_FILE_BUILT_IN_ONLY};
use pill_plugin::runner::{check_blocked_flags, check_blocked_subcommands};
use pill_proto::integrations_exec::{pinned_config_spec_check, PinnedConfigFileSpec};
use serde_json::{json, Value};

fn folder(name: &str) -> PathBuf {
    // Each path whole, for the merge train's guard of what tests read.
    match name {
        "conftest" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/conftest"),
        "contabo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/contabo"),
        other => panic!("no path for {other}"),
    }
}

fn raw(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(folder(name).join("pill-plugin.json")).unwrap()).unwrap()
}

/// What the validator says of `name`'s manifest with `change` made: read,
/// then checked as a package pill ships.
fn verdict(name: &str, change: impl Fn(&mut Value)) -> Result<(), String> {
    let mut raw = raw(name);
    change(&mut raw);
    IntegrationManifest::from_value(raw)?.check(None, true).map_err(|wrong| wrong.join("; "))
}

fn refused(change: impl Fn(&mut Value), why: &str) {
    let said = verdict("conftest", change).expect_err(why);
    assert!(said.contains(why), "{why}: {said}");
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

#[test]
fn conftest_is_given_an_empty_file_and_asks_for_no_secret() {
    let manifest = IntegrationManifest::from_value(raw("conftest")).unwrap();
    assert_eq!(manifest.check(Some(&folder("conftest")), true), Ok(()));
    let spec = manifest.pinned_config_file().expect("a pinned config file");
    assert_eq!(spec, PinnedConfigFileSpec { flag: "--config-file".into(), extension: "toml".into(), content: String::new() });
    assert_eq!(pinned_config_spec_check(&spec), Ok(()), "the node takes what the hub plans");
    assert!(manifest.secret_envs().is_empty());
    let contabo = IntegrationManifest::from_value(raw("contabo")).unwrap();
    assert_eq!(contabo.pinned_config_file(), None, "a manifest that names none has none");
    // What reaches the network, or another config file, is refused; the
    // everyday calls run.
    for call in [&["test", "x.yaml", "--config-file", "conftest.toml"][..], &["--config-file=conftest.toml", "test", "x.yaml"], &["test", "x.yaml", "-c", "conftest.toml"], &["test", "x.yaml", "-cconftest.toml"], &["test", "--update", "https://example.com/x.rego", "x.yaml"], &["test", "-u", "x", "x.yaml"], &["pull", "x"], &["push", "x"], &["plugin", "install", "x"]] {
        let argv = strings(call);
        assert!(check_blocked_subcommands(&manifest, &argv).is_err() || check_blocked_flags(&manifest, &argv).is_err(), "{argv:?} is refused");
    }
    for call in [&["test", "deploy.yaml"][..], &["test", "-p", "policy/", "-o", "json", "k8s/"], &["verify", "-p", "policy/"], &["parse", "Dockerfile"], &["test", "--namespace", "x", "x.yaml"], &["test", "--all-namespaces", "x.yaml"]] {
        let argv = strings(call);
        assert!(check_blocked_subcommands(&manifest, &argv).is_ok() && check_blocked_flags(&manifest, &argv).is_ok(), "{argv:?} runs");
    }
}

/// Its text can steer the program unseen, so it is an audited built-in's
/// alone: never a plugin of the owner's, whatever that says of itself.
#[test]
fn a_pinned_config_file_is_an_audited_built_ins_alone() {
    let read = |change: &dyn Fn(&mut Value)| {
        let mut raw = raw("conftest");
        change(&mut raw);
        IntegrationManifest::from_value(raw).unwrap()
    };
    let says = |manifest: &IntegrationManifest, allow_built_in: bool| manifest.check(None, allow_built_in).is_err_and(|wrong| wrong.iter().any(|why| why == PINNED_CONFIG_FILE_BUILT_IN_ONLY));
    let shipped = read(&|_| {});
    assert_eq!(shipped.check(None, true), Ok(()));
    // The same package, read as one Pill does not ship.
    assert!(says(&shipped, false));
    assert!(says(&read(&|m| m["tier"] = json!("custom")), true));
    assert!(says(&read(&|m| m["built_in"] = json!(false)), true));
    // Without the file, none is refused for it.
    let bare = read(&|m| {
        m["profiles"].as_object_mut().unwrap().remove("pinned_config_file");
    });
    assert!(!says(&bare, false) && bare.check(None, true).is_ok());
}

#[test]
fn the_validator_refuses_each_bad_file_for_its_own_reason() {
    fn file(m: &mut Value) -> &mut Value {
        &mut m["profiles"]["pinned_config_file"]
    }
    fn unblock(m: &mut Value) {
        m["runtime"]["blocked_flags"].as_array_mut().unwrap().retain(|entry| entry["flag"] != "--config-file");
    }
    assert_eq!(verdict("conftest", |m| file(m)["content"] = json!("[a]\nb = 1\n")), Ok(()));
    assert_eq!(verdict("conftest", |m| file(m)["flag"] = json!("--config-file=")), Ok(()));
    assert_eq!(verdict("conftest", |m| file(m)["flag"] = json!("-c")), Ok(()), "a short flag, blocked too");
    // A caller could pass the flag.
    let open = "profiles.pinned_config_file.flag --config-file is not in runtime.blocked_flags for every subcommand and level";
    refused(unblock, open);
    refused(
        |m| {
            unblock(m);
            m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "--config-file", "subcommand": ["test"] }));
        },
        open,
    );
    refused(
        |m| {
            unblock(m);
            m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "--config-file", "tier": "read_only" }));
        },
        open,
    );
    // The manifest passes it itself.
    refused(|m| m["runtime"]["args"] = json!(["--config-file=/etc/x.toml"]), "is passed by runtime.args too");
    refused(|m| m["runtime"]["tier_runtime"] = json!({ "standard": { "args": ["--config-file=x"] } }), "is passed by runtime.tier_runtime.standard.args too");
    refused(
        |m| {
            m["profiles"]["isolation"] = json!("config_dir_flag");
            m["profiles"]["config_dir_flag"] = json!("--config-file");
        },
        "is profiles.config_dir_flag too",
    );
    refused(
        |m| {
            m["runtime"]["normalize_blocked_flags"] = json!(true);
            m["runtime"]["args"] = json!(["--configFile=x"]);
        },
        "is passed by runtime.args too",
    );
    // Its own shape.
    refused(|m| file(m)["flag"] = json!("--config-file/x"), "is not a flag");
    for extension in ["", ".toml", "TOML", "../x", "tar.gz"] {
        refused(|m| file(m)["extension"] = json!(extension), "profiles.pinned_config_file.extension");
    }
    refused(|m| file(m)["content"] = json!("a\u{0}b"), "profiles.pinned_config_file.content");
    refused(|m| file(m)["content"] = json!("x".repeat(64 * 1024 + 1)), "at most 65536");
    assert!(verdict("conftest", |m| file(m)["path"] = json!("x")).is_err(), "a key it does not take");
    // A run has one config file, and only a cli's has any.
    let both = verdict("contabo", |m| {
        m["profiles"]["pinned_config_file"] = json!({ "flag": "--settings", "extension": "toml" });
        m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "--settings" }));
    });
    assert!(both.unwrap_err().contains("profiles.pinned_config_file and profiles.secret_config_file"));
    refused(|m| m["runtime"]["mode"] = json!("stdio_mcp"), "profiles.pinned_config_file is for a cli");
    refused(|m| m["runtime"]["mode"] = json!("remote_mcp"), "profiles.pinned_config_file: a remote MCP server runs no program");
}
