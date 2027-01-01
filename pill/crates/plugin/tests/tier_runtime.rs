//! Per-level runtime pins (`runtime.tier_runtime`) and the caller
//! isolation-flag guard (`itm_01M9QGEQP5P0TT8NQ9RTFZW91Q`, `#10230` P2-1 and
//! P2-6): a level's own switch (wacli's `WACLI_READONLY=1`, zizmor's
//! `ZIZMOR_OFFLINE=true`) is pinned by pill on an agent's run, and no
//! caller passes a flag pill passes itself: the profile's own
//! (`config_dir_flag`, `profile_flag`) or a level's.

// The tests that run programs or make links are Unix-only: elsewhere what
// only they use is unused.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{apply_tier_pins, check_blocked_flags, check_blocked_flags_for_tier, exec_integration, exec_setup_step, resolve_profile_env, ExecRequest, ProfileId, RunnerError};
use serde_json::{json, Value};

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// Sets `value` at `path` (object keys), making objects on the way.
fn set(target: &mut Value, path: &[&str], value: Value) {
    let (last, parents) = path.split_last().unwrap();
    let mut here = target;
    for key in parents {
        here = here.as_object_mut().unwrap().entry(key.to_string()).or_insert_with(|| json!({}));
    }
    here.as_object_mut().unwrap().insert(last.to_string(), value);
}

/// A sound custom CLI with a profile flag and two levels, no blocked flags
/// of its own.
fn manifest(command: &str) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.chat",
        "name": "Chat",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "Example",
        "icon": "icon.svg",
        "summary": "Chats, read and sent, for agents",
        "category": "software_cloud",
        "tier": "custom",
        "license": "MIT",
        "binary_name": command,
        "install": {
            "strategy": "github_release",
            "version": "1.0.0",
            "sha256": { "darwin_arm64": SHA_A, "linux_x86_64": SHA_A },
            "download_urls": {
                "darwin_arm64": "https://github.com/example/chat/releases/download/v1.0.0/chat_darwin_arm64",
                "linux_x86_64": "https://github.com/example/chat/releases/download/v1.0.0/chat_linux_x86_64"
            }
        },
        "runtime": {
            "mode": "cli",
            "command": command,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": true, "isolation": "config_dir_flag", "config_dir_flag": "--store", "default_profile": "work" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "Chat: read and send.", "capability_tags": ["chat"], "quick_examples": [], "safety_notes": [] }
    })
}

fn parse(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("parses")
}

fn ok(value: Value) -> IntegrationManifest {
    let manifest = parse(value);
    assert_eq!(manifest.check(None, false), Ok(()));
    manifest
}

fn wrong(value: Value) -> Vec<String> {
    parse(value).check(None, false).expect_err("refused")
}

fn says(wrong: &[String], words: &str) {
    assert!(wrong.iter().any(|w| w.contains(words)), "expected {words:?} in {wrong:#?}");
}

fn with_pins(pins: Value) -> Value {
    let mut value = manifest("chat");
    set(&mut value, &["runtime", "tier_runtime"], pins);
    value
}

#[test]
fn a_callers_copy_of_the_profiles_own_flag_is_refused_unlisted() {
    let chat = ok(manifest("chat"));
    assert!(chat.runtime.blocked_flags.is_empty(), "nothing listed by the manifest");
    let flags: Vec<String> = chat.implicit_blocked_flags().into_iter().map(|rule| rule.flag).collect();
    assert_eq!(flags, v(&["--store"]));
    for caller in [v(&["--store", "personal", "send"]), v(&["send", "--store=/home/me/.wacli"]), v(&["--STORE", "x"]), v(&["--", "--store", "x"])] {
        assert!(matches!(check_blocked_flags(&chat, &caller), Err(RunnerError::BlockedFlag { ref flag, .. }) if flag == "--store"), "{caller:?}");
        for tier in CapabilityTier::ALL {
            assert!(check_blocked_flags_for_tier(&chat, tier, &caller).is_err(), "at every level: {tier:?} {caller:?}");
        }
    }
    for caller in [v(&["send", "--store-name", "x"]), v(&["messages", "list"]), v(&["search", "store"])] {
        assert!(check_blocked_flags(&chat, &caller).is_ok(), "{caller:?}");
    }

    // `profile_flag`, written to join its value (`--profile=`).
    let mut joined = manifest("chat");
    set(&mut joined, &["profiles"], json!({ "multi_profile": true, "isolation": "profile_flag", "profile_flag": "--profile=", "default_profile": "work" }));
    let joined = ok(joined);
    assert_eq!(joined.implicit_blocked_flags().into_iter().map(|rule| rule.flag).collect::<Vec<_>>(), v(&["--profile"]));
    assert!(check_blocked_flags(&joined, &v(&["--profile=personal", "rides", "status"])).is_err());
    assert!(check_blocked_flags(&joined, &v(&["rides", "status", "--profile", "personal"])).is_err());

    // A manifest that lists it already keeps one rule, its own.
    let mut listed = manifest("chat");
    set(&mut listed, &["runtime", "blocked_flags"], json!([{ "flag": "--store" }, { "subcommand": ["sync"], "flag": "--webhook" }]));
    let listed = ok(listed);
    let rules = listed.caller_blocked_flags();
    assert_eq!(rules.len(), 2, "{rules:?}");
    assert_eq!(rules.iter().filter(|rule| rule.flag.eq_ignore_ascii_case("--store")).count(), 1);

    // Declared but not used for isolation: still the tool's way to another
    // profile's folder, so still refused.
    let mut declared = manifest("chat");
    set(&mut declared, &["profiles"], json!({ "multi_profile": true, "isolation": "xdg_env", "config_dir_flag": "--config-dir", "default_profile": "work" }));
    assert!(check_blocked_flags(&ok(declared), &v(&["--config-dir", "/tmp/other"])).is_err());
}

/// `#24010` P2-1: a one-letter flag is its case (`-P` is not `-p`), as the
/// matchers read it, so a listed `-p` never stands in for the profile's
/// `-P`, and `-C` and `-c` are two flags, both held.
#[test]
fn a_one_letter_profile_flag_is_held_by_its_own_case() {
    assert!(pill_plugin::integration::same_flag("--Store", "--store"));
    assert!(!pill_plugin::integration::same_flag("-P", "-p"));
    assert!(pill_plugin::integration::same_flag("-RC", "-rc"), "longer single-dash flags read any case");

    let mut listed = manifest("chat");
    set(&mut listed, &["profiles"], json!({ "multi_profile": true, "isolation": "profile_flag", "profile_flag": "-P", "default_profile": "work" }));
    set(&mut listed, &["runtime", "blocked_flags"], json!([{ "flag": "-p" }]));
    let listed = ok(listed);
    let flags: Vec<String> = listed.caller_blocked_flags().into_iter().map(|rule| rule.flag).collect();
    assert_eq!(flags, v(&["-p", "-P"]));
    for caller in [v(&["-P", "other", "list"]), v(&["list", "-P=other"]), v(&["-xP", "other"])] {
        assert!(check_blocked_flags(&listed, &caller).is_err(), "{caller:?}");
    }

    let mut both = manifest("chat");
    set(&mut both, &["profiles"], json!({ "multi_profile": true, "isolation": "config_dir_flag", "config_dir_flag": "-C", "profile_flag": "-c", "default_profile": "work" }));
    let both = ok(both);
    assert_eq!(both.implicit_blocked_flags().into_iter().map(|rule| rule.flag).collect::<Vec<_>>(), v(&["-C", "-c"]));
    for caller in [v(&["-C", "/tmp/other", "list"]), v(&["-c", "other", "list"])] {
        assert!(check_blocked_flags(&both, &caller).is_err(), "{caller:?}");
    }
}

#[test]
fn a_levels_pins_are_checked_whole() {
    let chat = ok(with_pins(json!({ "read_only": { "args": ["--read-only", "--mode=read"], "env": { "CHAT_READONLY": "1", "CHAT_TOOLS": "list,read" } } })));
    let read = chat.runtime.tier_pins(Some(CapabilityTier::ReadOnly));
    assert_eq!(read.args, v(&["--read-only", "--mode=read"]));
    assert_eq!(read.env.get("CHAT_READONLY").map(String::as_str), Some("1"));
    assert!(chat.runtime.tier_pins(Some(CapabilityTier::Standard)).args.is_empty(), "a level left out pins nothing");
    assert_eq!(chat.runtime.tier_pins(None), read, "unknown: the lowest level offered");
    // Every pinned flag is a caller's at no level, `=value` or not.
    let implicit: Vec<String> = chat.implicit_blocked_flags().into_iter().map(|rule| rule.flag).collect();
    assert_eq!(implicit, v(&["--store", "--read-only", "--mode"]));
    for caller in [v(&["--read-only=false", "send"]), v(&["send", "--mode", "write"])] {
        assert!(check_blocked_flags_for_tier(&chat, CapabilityTier::Standard, &caller).is_err(), "{caller:?}");
    }

    // Standard only offered: unknown is standard.
    let mut standard = with_pins(json!({ "standard": { "env": { "CHAT_CONFIRM": "always" } } }));
    set(&mut standard, &["runtime", "capability_tiers"], json!(["standard", "admin"]));
    let standard = ok(standard);
    assert_eq!(standard.runtime.tier_pins(None).env.get("CHAT_CONFIRM").map(String::as_str), Some("always"));
    assert!(standard.runtime.tier_pins(Some(CapabilityTier::Admin)).env.is_empty());

    for (pins, words) in [
        (json!({ "admin": { "env": { "CHAT_X": "1" } } }), "does not offer that level"),
        (json!({ "read_only": {} }), "pins nothing"),
        (json!({}), "lists no level"),
        (json!({ "read_only": { "args": ["-r"] } }), "is not one long flag"),
        (json!({ "read_only": { "args": ["send"] } }), "is not one long flag"),
        (json!({ "read_only": { "args": ["--mode", "read"] } }), "is not one long flag"),
        (json!({ "read_only": { "args": ["--mode=$(id)"] } }), "is not one long flag"),
        (json!({ "read_only": { "args": ["--store=/tmp/x"] } }), "is not one long flag"),
        (json!({ "read_only": { "args": ["--store"] } }), "the profile's own flag"),
        (json!({ "read_only": { "args": ["--x", "--X=1"] } }), "pinned twice"),
        (json!({ "read_only": { "env": { "LD_PRELOAD": "1" } } }), "may not be set"),
        (json!({ "read_only": { "env": { "XDG_CONFIG_HOME": "x" } } }), "may not be set"),
        (json!({ "read_only": { "env": { "NODE_TLS_REJECT_UNAUTHORIZED": "0" } } }), "may not be set"),
        (json!({ "read_only": { "env": { "HTTPS_PROXY": "x" } } }), "may not be set"),
        (json!({ "read_only": { "env": { "DO_NOT_TRACK": "1" } } }), "Pill forces"),
        (json!({ "read_only": { "env": { "chat_x": "1" } } }), "not an environment variable name"),
        (json!({ "read_only": { "env": { "CHAT_DIR": "/home/me" } } }), "not a plain value"),
        (json!({ "read_only": { "env": { "CHAT_X": "a b" } } }), "not a plain value"),
    ] {
        says(&wrong(with_pins(pins)), words);
    }

    // Never a secret's or an override's variable, never past 8.
    let mut secret = with_pins(json!({ "read_only": { "env": { "CHAT_TOKEN": "x" } } }));
    set(&mut secret, &["auth"], json!({ "flow": "api_key_guided", "secrets": [{ "name": "token", "env": "CHAT_TOKEN", "label": "Token" }] }));
    says(&wrong(secret), "profile or secret variable");
    let mut overridden = with_pins(json!({ "read_only": { "env": { "CHAT_COLOR": "0" } } }));
    set(&mut overridden, &["runtime", "env_overrides"], json!({ "CHAT_COLOR": "0" }));
    says(&wrong(overridden), "env_overrides already");
    let many: serde_json::Map<String, Value> = (0..9).map(|i| (format!("CHAT_{i}"), json!("1"))).collect();
    says(&wrong(with_pins(json!({ "read_only": { "env": many } }))), "more than 8");
    let mut pinned_args = with_pins(json!({ "read_only": { "args": ["--quiet"] } }));
    set(&mut pinned_args, &["runtime", "args"], json!(["--quiet"]));
    says(&wrong(pinned_args), "runtime.args already");

    // A cli, or a stdio server (the hub hosts one for each level that pins
    // something), held to the same checks; never a hosted server.
    let mut server = with_pins(json!({ "read_only": { "args": ["--read-only"], "env": { "CHAT_READONLY": "1" } } }));
    set(&mut server, &["runtime", "mode"], json!("stdio_mcp"));
    let served = ok(server.clone());
    assert_eq!(served.runtime.tier_pins(Some(CapabilityTier::ReadOnly)).args, v(&["--read-only"]));
    let mut unsafe_pin = server.clone();
    set(&mut unsafe_pin, &["runtime", "tier_runtime"], json!({ "read_only": { "env": { "NODE_OPTIONS": "x" } } }));
    says(&wrong(unsafe_pin), "may not be set");
    set(&mut server, &["runtime", "mode"], json!("remote_mcp"));
    says(&wrong(server), "runs no program to pin");
    let mut unoffered = with_pins(json!({ "read_only": { "env": { "CHAT_READONLY": "1" } } }));
    unoffered["runtime"].as_object_mut().unwrap().remove("capability_tiers");
    says(&wrong(unoffered), "needs runtime.capability_tiers");
}

#[test]
fn pins_go_after_the_profiles_flag_and_beside_its_variables() {
    let chat = ok(with_pins(json!({ "read_only": { "args": ["--read-only"], "env": { "CHAT_READONLY": "1" } } })));
    let root = TempDir::new("pins");
    let profile = ProfileId::parse("work").unwrap();
    let mut resolved = resolve_profile_env(&chat, root.path(), &profile, &BTreeMap::new()).unwrap();
    assert_eq!(resolved.prefix_args.len(), 2, "the profile's flag and folder alone: {:?}", resolved.prefix_args);
    assert!(!resolved.env.contains_key("CHAT_READONLY"), "not on a setup step");
    apply_tier_pins(&chat, &mut resolved, Some(CapabilityTier::Standard)).unwrap();
    assert_eq!(resolved.prefix_args.len(), 2, "standard pins nothing");
    apply_tier_pins(&chat, &mut resolved, None).unwrap();
    assert_eq!(resolved.prefix_args[0], "--store");
    assert_eq!(resolved.prefix_args[2..], v(&["--read-only"]));
    assert_eq!(resolved.env.get("CHAT_READONLY").map(String::as_str), Some("1"));
    // Twice is a conflict, refused, never a silent second value.
    assert!(apply_tier_pins(&chat, &mut resolved, None).is_err());
}

fn program(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|path| std::env::split_paths(&path).map(|dir| dir.join(name)).find(|candidate| candidate.is_file()))
        .unwrap_or_else(|| panic!("{name} is on the PATH"))
}

#[cfg(unix)]
#[tokio::test]
async fn an_agents_run_holds_its_levels_switch_and_the_owners_setup_never_does() {
    let root = TempDir::new("exec");
    let profile = ProfileId::parse("work").unwrap();
    let secrets = BTreeMap::new();

    // The flags: after the profile's, ahead of the caller's words.
    let mut echoed = manifest("echo");
    set(&mut echoed, &["runtime", "tier_runtime"], json!({ "read_only": { "args": ["--read-only"] } }));
    let echoed = ok(echoed);
    let echo = program("echo");
    let argv = v(&["messages", "list"]);
    let request = || ExecRequest { manifest: &echoed, program: &echo, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 4096, cwd: None, package_dir: None };
    let ran = exec_integration(request()).await.unwrap().stdout_text();
    let words: Vec<&str> = ran.split_whitespace().collect();
    assert_eq!(words.len(), 5, "{ran}");
    assert_eq!((words[0], words[2], words[3], words[4]), ("--store", "--read-only", "messages", "list"), "{ran}");
    let setup = exec_setup_step(request()).await.unwrap().stdout_text();
    assert!(!setup.contains("--read-only"), "the owner's own step is no level's: {setup}");

    // A caller's copy of either flag is refused before anything runs.
    for caller in [v(&["--store", "other", "messages", "list"]), v(&["--read-only=false", "send"])] {
        let request = ExecRequest { manifest: &echoed, program: &echo, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &caller, timeout_ms: 5_000, max_output_bytes: 4096, cwd: None, package_dir: None };
        assert!(matches!(exec_integration(request).await, Err(RunnerError::BlockedFlag { .. })), "{caller:?}");
    }

    // The variables: in the program's environment, on an agent's run alone.
    let mut printed = manifest("printenv");
    set(&mut printed, &["profiles"], json!({ "multi_profile": true, "isolation": "xdg_env", "default_profile": "work" }));
    set(&mut printed, &["runtime", "tier_runtime"], json!({ "read_only": { "env": { "CHAT_READONLY": "1" } } }));
    let printed = ok(printed);
    let printenv = program("printenv");
    let argv = v(&["CHAT_READONLY"]);
    let request = || ExecRequest { manifest: &printed, program: &printenv, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 4096, cwd: None, package_dir: None };
    assert_eq!(exec_integration(request()).await.unwrap().stdout_text().trim(), "1");
    let setup = exec_setup_step(request()).await.unwrap();
    assert_eq!(setup.stdout_text().trim(), "", "never on a setup step");
}

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "wacli" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wacli"),
        "zizmor" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zizmor"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

/// The catalog's own: each loads, checks as a built-in, and pins its tool's
/// read-only switch at read-only alone.
#[test]
fn wacli_and_zizmor_pin_their_own_read_only_switches() {
    for (folder, name, value) in [("wacli", "WACLI_READONLY", "1"), ("zizmor", "ZIZMOR_OFFLINE", "true")] {
        let package = folder_of(folder);
        let text = std::fs::read_to_string(package.join("pill-plugin.json")).unwrap();
        let manifest = IntegrationManifest::from_json(&text).unwrap();
        assert_eq!(manifest.check(Some(&package), true), Ok(()), "{folder}");
        let read = manifest.runtime.tier_pins(Some(CapabilityTier::ReadOnly));
        assert_eq!(read.env.get(name).map(String::as_str), Some(value), "{folder}");
        assert!(read.args.is_empty(), "{folder}: a variable no caller's word unsets");
        assert_eq!(manifest.runtime.tier_pins(None), read, "{folder}: unknown is read-only");
        for tier in [CapabilityTier::Standard, CapabilityTier::Admin] {
            assert!(manifest.runtime.tier_pins(Some(tier)).env.is_empty(), "{folder} {tier:?}");
        }
    }
    // wacli's store is never a caller's to name.
    let package = folder_of("wacli");
    let wacli = IntegrationManifest::from_json(&std::fs::read_to_string(package.join("pill-plugin.json")).unwrap()).unwrap();
    assert!(check_blocked_flags(&wacli, &v(&["--store", "/home/me/.wacli", "send", "text"])).is_err());
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pill-tier-{label}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
