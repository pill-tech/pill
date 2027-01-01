//! `runtime.block_dotted_flags` (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`, Step 0
//! spec `waves/active` #17069): a CLI built on `yargs` (dot-notation on by
//! default) reads `--sandbox.x=1`, `--no-analytics.x` or `-s.x` as a nested
//! option on the flag's name, past every exact-name `blocked_flags` entry
//! and pinned `runtime.args` flag (Review 2 #11852: Bruno's developer
//! sandbox, Neon's analytics, cf's temporary account).
//!
//! Checked here: the validator's rules for the field (a remote MCP and a
//! trigger), the runner refusing before anything starts on both its passes,
//! the manifest's own `runtime.args` and the host's setup steps left alone,
//! and the built-ins that turn it on, as shipped.

// The tests that run programs or make links are Unix-only: elsewhere what
// only they use is unused.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::IntegrationManifest;
use pill_plugin::runner::{check_blocked_dotted_flags, check_blocked_flags, check_blocked_subcommands, exec_integration, exec_setup_step, ExecRequest, ProfileId, RunnerError};
use serde_json::{json, Value};

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn helper(block: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.requests",
        "name": "Requests",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Runs request collections",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "echo",
            "blocked_flags": [{ "flag": "--sandbox" }, { "flag": "--no-sandbox" }],
            "block_dotted_flags": block,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "triggers": [{
            "id": "runs.finished",
            "name": "Run finished",
            "kind": "poll",
            "command_args": ["runs", "list", "--output=report.json", "--after={cursor}"],
            "poll_interval_secs": 60,
            "cursor_field": "at",
            "dedupe_key": "id"
        }],
        "agent_hints": { "summary_line": "Runs requests.", "capability_tags": ["requests"], "quick_examples": [], "safety_notes": [] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, false).err().unwrap_or_default()
}

fn about_it(found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|p| p.contains("dotted")).collect()
}

#[test]
fn the_validator_takes_a_boolean_and_reads_it_as_off_when_left_out() {
    for block in [json!(true), json!(false)] {
        assert_eq!(about_it(problems(helper(block.clone()))), Vec::<String>::new(), "{block}");
    }
    let on = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    assert!(on.runtime.block_dotted_flags());
    let mut raw = helper(json!(true));
    raw["runtime"].as_object_mut().unwrap().remove("block_dotted_flags");
    let left_out = IntegrationManifest::from_value(raw).unwrap();
    assert!(!left_out.runtime.block_dotted_flags() && left_out.runtime.block_dotted_flags.is_none());
    assert!(check_blocked_dotted_flags(&left_out, &v(&["run", "--sandbox.x=1"])).is_ok(), "only where the manifest says");
    for bad in [json!("true"), json!(1), json!([true])] {
        assert!(IntegrationManifest::from_value(helper(bad.clone())).is_err(), "{bad}: a boolean");
    }
}

#[test]
fn a_remote_mcp_says_nothing_of_dotted_flags_not_even_false() {
    for block in [json!(true), json!(false)] {
        let mut raw = helper(block.clone());
        raw["tier"] = json!("official_remote_mcp");
        raw.as_object_mut().unwrap().remove("triggers");
        raw["runtime"] = json!({
            "mode": "remote_mcp",
            "remote_mcp_url": "https://mcp.example.com/mcp",
            "block_dotted_flags": block,
            "os_support": ["macos", "linux"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only"]
        });
        let found = problems(raw);
        assert!(found.iter().any(|p| p.contains("runtime.block_dotted_flags is for a local program")), "{block}: {found:?}");
    }
}

#[test]
fn a_trigger_passes_no_dotted_flag_where_they_are_blocked() {
    let mut raw = helper(json!(true));
    raw["triggers"][0]["command_args"] = json!(["runs", "list", "--sandbox.x=1", "--after={cursor}"]);
    let found = problems(raw.clone());
    assert!(found.iter().any(|p| p == "trigger runs.finished: command_args pass a dotted flag, and runtime.block_dotted_flags refuses one"), "{found:?}");
    raw["runtime"]["block_dotted_flags"] = json!(false);
    assert_eq!(about_it(problems(raw)), Vec::<String>::new(), "only where the manifest says");
}

/// Every spelling the runner promises to catch, and words that run.
const REFUSED: &[&[&str]] = &[
    &["run", "req.bru", "--sandbox.x=1"],
    &["run", "--sandbox.developer", "req.bru"],
    &["run", "--no-sandbox.x"],
    &["run", "--sandbox.x=safe"],
    &["run", "--SANDBOX.X=1"],
    &["run", "---sandbox.x=1"],
    &["run", "--sandbox."],
    &["run", "--.sandbox"],
    &["run", "-s.x=1"],
    &["run", "-s.x", "1"],
    &["run", "--", "--sandbox.x=1"],
    // yargs `short-option-groups: false` (cf's `access curl`): long flags.
    &["run", "-sandbox.x=1"],
    &["run", "-sandbox.developer"],
    &["-analytics.x=1", "me"],
    &["-temporary-account.x=1", "zones", "list"],
    &["run", "-ab.c"],
    &["run", "-.b"],
    &["--analytics.x=1", "me"],
    &["--no-analytics.x", "me"],
    &["--temporary-account.x=1", "zones", "list"],
    &["zones", "list", "--temporaryAccount.x=1"],
];

const RUN: &[&[&str]] = &[
    &["run", "req.bru"],
    &["run", "requests/", "--env=prod.env"],
    &["run", "--env", "prod.env", "--output", "report.json"],
    &["run", "--", "./--a.b"],
    &["run", "--timeout", "-1.5"],
    &["run", "--timeout", "-.5"],
    &["run", "-d", "1.5", "-x=a.b"],
    &["--no-analytics", "me"],
];

#[test]
fn the_check_refuses_every_spelling_and_never_names_the_word() {
    let manifest = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    for argv in REFUSED {
        let err = check_blocked_dotted_flags(&manifest, &v(argv)).unwrap_err();
        assert!(matches!(err, RunnerError::BlockedDottedFlag), "{argv:?}: {err}");
        let said = err.to_string();
        assert!(said.starts_with("This integration never takes a dotted flag"), "{said}");
        assert!(!said.contains("sandbox") && !said.contains("analytics") && !said.contains("account"), "the word itself is never said: {said}");
    }
    for argv in RUN {
        assert!(check_blocked_dotted_flags(&manifest, &v(argv)).is_ok(), "{argv:?}");
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pill-dotted-{label}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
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

fn echo() -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|path| std::env::split_paths(&path).map(|dir| dir.join("echo")).find(|candidate| candidate.is_file()))
        .expect("echo is on the PATH")
}

#[cfg(unix)]
#[tokio::test]
async fn the_runner_refuses_before_anything_starts_and_setup_steps_are_the_hosts() {
    let manifest = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    let program = echo();
    let root = TempDir::new("exec");
    let profile = ProfileId::parse("default").unwrap();
    let secrets = BTreeMap::new();
    for argv in REFUSED {
        let argv = v(argv);
        let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        let err = exec_integration(request).await.unwrap_err();
        assert!(matches!(err, RunnerError::BlockedDottedFlag), "{argv:?}: {err}");
    }
    // Refused before anything starts: not even the profile's folder is made.
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none(), "a refused run leaves nothing behind");
    for argv in RUN {
        let argv = v(argv);
        let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        let ran = exec_integration(request).await.unwrap();
        assert_eq!(ran.stdout_text().trim(), argv.join(" "), "{argv:?}");
    }
    // A manifest's own setup step is the host's, as with the other lists.
    let argv = v(&["run", "--sandbox.x=1"]);
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert_eq!(exec_setup_step(request).await.unwrap().stdout_text().trim(), argv.join(" "));
}

/// A dotted flag the manifest itself pins in `runtime.args` is the
/// manifest's, never the caller's: it still runs.
#[cfg(unix)]
#[tokio::test]
async fn a_dotted_flag_in_the_manifests_own_args_still_runs() {
    let mut raw = helper(json!(true));
    raw["runtime"]["args"] = json!(["--reporter.pinned=json"]);
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    let program = echo();
    let root = TempDir::new("pinned");
    let profile = ProfileId::parse("default").unwrap();
    let secrets = BTreeMap::new();
    let argv = v(&["run", "req.bru"]);
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert_eq!(exec_integration(request).await.unwrap().stdout_text().trim(), "--reporter.pinned=json run req.bru");
    let argv = v(&["run", "--reporter.pinned=json"]);
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert!(matches!(exec_integration(request).await.unwrap_err(), RunnerError::BlockedDottedFlag), "the same word from the caller is refused");
}

/// The built-ins that turn it on (`yargs` CLIs with blocked or pinned
/// security and telemetry flags, `itm_01M9SP7G86TJJTMJSEVA6TVFNJ` audit),
/// with the Review 2 (#11852) proofs for each.
const ENABLED: &[(&str, &[&[&str]])] = &[
    ("bruno", &[&["run", "req.bru", "--sandbox.x=1"], &["run", "--sandbox.developer"], &["run", "--no-sandbox.x"], &["run", "--sandbox.x=safe"], &["run", "-s.x=1"], &["run", "-sandbox.developer"]]),
    ("cloudflare", &[&["--temporary-account.x=1", "zones", "list"], &["zones", "list", "--temporaryAccount.x=1"], &["-temporary-account.x=1", "zones", "list"]]),
    // glTF Transform's caporal folds `--allow.net` into `allowNet` (network reads).
    ("gltf-tools", &[&["inspect", "a.glb", "--allow.net"], &["--allow.net=true", "inspect", "a.glb"], &["validate", "a.glb", "--", "--allow.net"]]),
];

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "bruno" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/bruno"),
        "cloudflare" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/cloudflare"),
        "gltf-tools" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gltf-tools"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn builtin(folder: &str) -> IntegrationManifest {
    let dir = folder_of(folder);
    let raw = std::fs::read_to_string(dir.join("pill-plugin.json")).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let manifest = IntegrationManifest::from_json(&raw).unwrap_or_else(|err| panic!("{folder}: {err}"));
    manifest.check(Some(&dir), true).unwrap_or_else(|wrong| panic!("{folder} is valid as shipped: {wrong:?}"));
    manifest
}

fn refused(manifest: &IntegrationManifest, argv: &[String]) -> bool {
    check_blocked_subcommands(manifest, argv).is_err() || check_blocked_flags(manifest, argv).is_err() || check_blocked_dotted_flags(manifest, argv).is_err()
}

#[test]
fn the_yargs_built_ins_ship_with_dotted_flags_blocked_and_still_run_their_own_calls() {
    for (folder, proofs) in ENABLED {
        let manifest = builtin(folder);
        assert!(manifest.runtime.block_dotted_flags(), "{folder} turns it on");
        for argv in *proofs {
            let argv = v(argv);
            assert!(matches!(check_blocked_dotted_flags(&manifest, &argv), Err(RunnerError::BlockedDottedFlag)), "{folder} {argv:?}");
        }
        // Its own pinned args are never refused, and its examples run.
        assert!(check_blocked_dotted_flags(&manifest, &[]).is_ok());
        for example in &manifest.agent_hints.quick_examples {
            let words: Vec<String> = example.split_whitespace().skip(1).map(|w| w.trim_matches('\'').to_owned()).collect();
            assert!(check_blocked_dotted_flags(&manifest, &words).is_ok(), "{folder}: {example}");
        }
        for trigger in &manifest.triggers {
            assert!(check_blocked_dotted_flags(&manifest, &trigger.command_args).is_ok(), "{folder}: {}", trigger.id);
        }
    }
    // A dotted value, never a dotted flag, still runs.
    let bruno = builtin("bruno");
    for argv in [&["run", "req.bru"][..], &["run", "requests/", "--env", "dev"], &["run", "--env-file=prod.env", "--output", "report.json"]] {
        assert!(!refused(&bruno, &v(argv)), "{argv:?}");
    }
    let cloudflare = builtin("cloudflare");
    for argv in [&["zones", "list"][..], &["zones", "list", "--name", "a.example.com"], &["zones", "list", "--name=a.example.com"]] {
        assert!(!refused(&cloudflare, &v(argv)), "{argv:?}");
    }
}

/// A `yargs` CLI that pins its own `--no-analytics`: a dotted form of
/// either spelling, also after `--` or behind one dash, would turn it back
/// on and is refused, while the pinned word repeated by a caller, and a
/// dotted value, run. (Neon's CLI was this shape before its built-in moved
/// to Neon's hosted server.)
#[test]
fn a_dotted_form_of_a_pinned_no_flag_is_refused() {
    let mut raw = helper(json!(true));
    raw["runtime"]["args"] = json!(["--no-analytics"]);
    raw["runtime"]["blocked_flags"] = json!([{ "flag": "--analytics" }]);
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    for argv in [&["me", "--analytics.x=1"][..], &["--no-analytics.x", "me"], &["branches", "list", "--", "--analytics.x"], &["me", "-analytics.x=1"]] {
        assert!(matches!(check_blocked_dotted_flags(&manifest, &v(argv)), Err(RunnerError::BlockedDottedFlag)), "{argv:?}");
    }
    for argv in [&["me", "--output", "json"][..], &["--no-analytics", "me"], &["branches", "list", "--project-id", "a.b"]] {
        assert!(!refused(&manifest, &v(argv)), "{argv:?}");
    }
}
