//! `runtime.argparse_clusters` (`itm_01MAC4HQ3Y1Z4RXS34BRRC0BND`): CPython
//! before 3.11.9 and 3.12.0 to 3.12.2 `argparse` goes on reading the
//! text after `=` in a single-dash word of a flag that takes no value as
//! more short flags (`-m=b` is `-m -b`, `-m=ox` is `-m -o x`), past a
//! one-letter `blocked_flags` entry the shared rule matches only before
//! `=`. Python 3.11.9 and 3.12.3 fixed it; a machine's default Python may
//! be older.
//!
//! Checked here: the validator takes a boolean, reads it as off when left
//! out and refuses it on a remote MCP; the check refuses a blocked letter
//! after `=` (scoped to a subcommand and a level as the exact rule is),
//! runs a double-dash value and other letters, and is off where the
//! manifest does not say; a trigger's `command_args` are held to it; the
//! runner refuses before anything starts on the caller's own machine, and
//! the host's setup step is the host's; the runner's rule is the very one
//! the hub and the node hold (proto's `argparse_blocked_flag`); and the
//! audited Python `argparse` built-ins turn it on.

#[cfg(unix)]
use std::collections::BTreeMap;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{argparse_blocked_flag_in, blocked_flag_in, check_blocked_flags, check_blocked_flags_for_tier, RunnerError};
#[cfg(unix)]
use pill_plugin::runner::{exec_integration, exec_setup_step, ExecRequest, ProfileId};
use pill_proto::integrations_exec::{argparse_blocked_flag, argparse_blocked_flag_reason, passes_argparse_cluster_flag, passes_flag, BlockedFlagRule};
use serde_json::{json, Value};

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn helper(argparse: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.cites",
        "name": "Cites",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Finds citations",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "echo",
            "blocked_flags": [
                { "flag": "-b" },
                { "flag": "--browse" },
                { "flag": "-o", "tier": "read_only" },
                { "flag": "-x", "subcommand": ["process"] }
            ],
            "argparse_clusters": argparse,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "triggers": [{
            "id": "cites.new",
            "name": "New citation",
            "kind": "poll",
            "command_args": ["lookup", "-s", "--after={cursor}"],
            "poll_interval_secs": 60,
            "cursor_field": "at",
            "dedupe_key": "id"
        }],
        "agent_hints": { "summary_line": "Finds citations.", "capability_tags": ["citations"], "quick_examples": [], "safety_notes": [] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, false).err().unwrap_or_default()
}

fn about_it(found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|p| p.contains("argparse_clusters") || p.contains("blocked flag")).collect()
}

fn blocked(manifest: &IntegrationManifest, argv: &[&str]) -> Option<String> {
    match check_blocked_flags(manifest, &v(argv)) {
        Err(RunnerError::BlockedFlag { flag, .. }) => Some(flag),
        Err(other) => panic!("{argv:?}: {other}"),
        Ok(()) => None,
    }
}

#[test]
fn the_rule_reads_one_letter_after_the_equals_sign_of_a_single_dash_word_alone() {
    for (word, flag) in [("-m=b", "-b"), ("-m=ob", "-b"), ("-m=ox", "-o"), ("-s=xb", "-b"), ("-m=b=1", "-b"), ("-rn=b", "-b"), ("-=b", "-b"), ("-m=\nb", "-b")] {
        assert!(passes_argparse_cluster_flag(word, flag), "{word:?} {flag}");
    }
    for (word, flag, why) in [
        ("-m=B", "-b", "case-sensitive"),
        ("-m=x", "-b", "another letter"),
        ("-mb", "-b", "before `=` is the exact rule's"),
        ("-b=1", "-b", "before `=` is the exact rule's"),
        ("--mode=b", "-b", "a double-dash word"),
        ("--b=b", "-b", "a double-dash word"),
        ("-m=browse", "--browse", "a long flag is never read here"),
        ("-m=rc", "-rc", "argparse reads one letter at a time"),
        ("-m", "-b", "no `=`"),
    ] {
        assert!(!passes_argparse_cluster_flag(word, flag), "{word:?} {flag}: {why}");
    }
    // Whitespace around a word hides nothing, as for every rule on a
    // caller's words; a list item or a note is no flag.
    for word in [" -m=b", "-m=b ", "\t-m=b\n", "\u{a0}-m=xb\u{2003}"] {
        assert!(passes_argparse_cluster_flag(word, "-b"), "{word:?}");
    }
    for word in [" --mode=b", " - m=b", "\n- x = b"] {
        assert!(!passes_argparse_cluster_flag(word, "-b"), "{word:?}");
    }
    // Before `=` stays the exact rule's, after `=` this one's: together, a
    // letter anywhere in a single-dash word.
    for word in ["-b", "-mb", "-mb=1", "-m=b"] {
        assert!(passes_flag(word, "-b") || passes_argparse_cluster_flag(word, "-b"), "{word:?}");
    }
}

#[test]
fn the_validator_takes_a_boolean_and_reads_it_as_off_when_left_out() {
    for on in [json!(true), json!(false)] {
        assert_eq!(about_it(problems(helper(on.clone()))), Vec::<String>::new(), "{on}");
    }
    let on = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    assert!(on.runtime.argparse_clusters());
    let mut raw = helper(json!(true));
    raw["runtime"].as_object_mut().unwrap().remove("argparse_clusters");
    let left_out = IntegrationManifest::from_value(raw).unwrap();
    assert!(!left_out.runtime.argparse_clusters() && left_out.runtime.argparse_clusters.is_none());
    assert_eq!(blocked(&left_out, &["lookup", "-s=b"]), None, "only where the manifest says");
    let off = IntegrationManifest::from_value(helper(json!(false))).unwrap();
    assert_eq!(blocked(&off, &["lookup", "-s=b"]), None, "off is off");
    for bad in [json!("true"), json!(1), json!([true])] {
        assert!(IntegrationManifest::from_value(helper(bad.clone())).is_err(), "{bad}: a boolean");
    }
}

#[test]
fn a_remote_mcp_says_nothing_of_argparse_clusters_not_even_false() {
    for on in [json!(true), json!(false)] {
        let mut raw = helper(on.clone());
        raw["tier"] = json!("official_remote_mcp");
        raw.as_object_mut().unwrap().remove("triggers");
        raw["runtime"] = json!({
            "mode": "remote_mcp",
            "remote_mcp_url": "https://mcp.example.com/mcp",
            "argparse_clusters": on,
            "os_support": ["macos", "linux"],
            "execution_locality": "hub_direct",
            "capability_tiers": ["read_only"]
        });
        let found = problems(raw);
        assert!(found.iter().any(|p| p.contains("runtime.argparse_clusters is for a local program")), "{on}: {found:?}");
    }
}

#[test]
fn the_check_refuses_a_blocked_letter_after_the_equals_sign_scoped_as_the_exact_rule_is() {
    let manifest = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    for (argv, entry) in [
        (&["process", "-m=b", "-i", "brief.md"][..], "-b"),
        (&["lookup", "-s=b", "347 U.S. 483"], "-b"),
        (&["lookup", "-n=sb"], "-b"),
        (&["lookup", "--", "-s=b"], "-b"),
        (&["process", "-m=x"], "-x"),
    ] {
        assert_eq!(blocked(&manifest, argv).as_deref(), Some(entry), "{argv:?}");
    }
    for argv in [&["lookup", "-m=x"][..], &["lookup", "-s"], &["lookup", "--mode=b"], &["lookup", "-m=B"], &["lookup", "-m", "b"], &["lookup", "./-m=b"]] {
        assert_eq!(blocked(&manifest, argv), None, "{argv:?}");
    }
    // A level's own entry holds at that level alone.
    let write = v(&["lookup", "-m=ox", "347 U.S. 483"]);
    assert!(matches!(check_blocked_flags_for_tier(&manifest, CapabilityTier::ReadOnly, &write), Err(RunnerError::BlockedFlag { flag, .. }) if flag == "-o"));
    assert!(check_blocked_flags_for_tier(&manifest, CapabilityTier::Standard, &write).is_ok());
    assert!(check_blocked_flags(&manifest, &write).is_ok(), "the every-level check holds no level's own entry");
    // Fails safe: a value given after `=` that holds a blocked letter.
    assert_eq!(blocked(&manifest, &["lookup", "-p=build"]).as_deref(), Some("-b"));
    assert_eq!(blocked(&manifest, &["lookup", "-p", "build"]), None, "the value as its own word runs");
}

/// Step 3 P2-2: a refusal found only after `=` says how to pass a value
/// instead (the fail safe refuses `-p=build`), in the hub's and the node's
/// words; an exact or cluster refusal (`-b`, `-mb`) is said as it was.
#[test]
fn a_refusal_after_the_equals_sign_says_how_to_pass_a_value_and_the_exact_one_is_as_it_was() {
    const HOW: &str = "pass a short flag's value as its own word (`-c value`) or as `--long=value`";
    let manifest = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    for argv in [&["lookup", "-m=b"][..], &["lookup", "-p=build"], &["lookup", "-v=c", "-s=xb"]] {
        let err = check_blocked_flags(&manifest, &v(argv)).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedFlag { flag, argparse_tail: true, .. } if flag == "-b"), "{argv:?}: {err:?}");
        let said = err.to_string();
        let rule = BlockedFlagRule { subcommand: None, flag: "-b".into() };
        assert_eq!(said, argparse_blocked_flag_reason(&rule, "this integration"), "{argv:?}: the hub's and the node's words");
        assert!(said.starts_with("the flag `-b` is blocked for this integration; ") && said.contains(HOW), "{argv:?}: {said}");
        assert!(!said.contains("build") && !said.contains("-m=b"), "{argv:?}: never the caller's word: {said}");
    }
    let scoped = check_blocked_flags(&manifest, &v(&["process", "-m=x"])).unwrap_err().to_string();
    assert!(scoped.starts_with("the flag `-x` is blocked for `process` in this integration; ") && scoped.contains(HOW), "{scoped}");
    for argv in [&["lookup", "-b"][..], &["lookup", "-mb"], &["lookup", "-mb=1"], &["lookup", "--browse"]] {
        let err = check_blocked_flags(&manifest, &v(argv)).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedFlag { argparse_tail: false, .. }), "{argv:?}: {err:?}");
        let said = err.to_string();
        assert!(said.ends_with("is blocked for this integration") && !said.contains(HOW), "{argv:?}: {said}");
    }
}

#[test]
fn a_trigger_passes_no_blocked_letter_after_an_equals_sign_where_the_manifest_reads_argparse_clusters() {
    let mut raw = helper(json!(true));
    raw["triggers"][0]["command_args"] = json!(["lookup", "-s=b", "--after={cursor}"]);
    let found = problems(raw.clone());
    assert!(found.iter().any(|p| p == "trigger cites.new: command_args pass blocked flag \"-b\""), "{found:?}");
    raw["runtime"]["argparse_clusters"] = json!(false);
    assert_eq!(about_it(problems(raw)), Vec::<String>::new(), "only where the manifest says");
}

#[test]
fn the_runners_rule_is_the_hubs_and_the_nodes() {
    let manifest = IntegrationManifest::from_value(helper(json!(true))).unwrap();
    let rules = manifest.caller_blocked_flags();
    let proto: Vec<BlockedFlagRule> = rules.iter().map(|entry| BlockedFlagRule { subcommand: entry.subcommand.clone(), flag: entry.flag.clone() }).collect();
    for caller in [
        v(&["process", "-m=b"]),
        v(&["lookup", "-m=x"]),
        v(&["process", "-m=x"]),
        v(&["lookup", "-m=ox"]),
        v(&["lookup", "--mode=b"]),
        v(&["lookup", "-mb"]),
        v(&["lookup", "-m=B"]),
        v(&["--", "-s=b"]),
        v(&["lookup"]),
    ] {
        for manifest_args in [v(&[]), v(&["process"])] {
            let runner = argparse_blocked_flag_in(&rules, &[], &manifest_args, &caller).map(|r| r.flag.clone());
            let shared = argparse_blocked_flag(&proto, &[], &manifest_args, &caller).map(|r| r.flag.clone());
            assert_eq!(runner, shared, "{manifest_args:?} {caller:?}");
        }
    }
    // The manifest's own words are never the caller's.
    assert!(argparse_blocked_flag_in(&rules, &v(&["-m=b"]), &v(&["-s=b"]), &v(&["lookup"])).is_none());
    // The exact rule is left as it was.
    assert!(blocked_flag_in(&rules, &[], &[], &v(&["lookup", "-m=b"])).is_none());
    assert!(blocked_flag_in(&rules, &[], &[], &v(&["lookup", "-mb"])).is_some());
}

#[cfg(unix)]
struct TempDir(PathBuf);

#[cfg(unix)]
impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pill-argparse-{label}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(unix)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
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
    // The runner on the caller's own machine knows no level: a level's own
    // entry holds too, the strictest reading.
    for (argv, entry) in [(&["lookup", "-s=b"][..], "-b"), (&["process", "-m=ox"], "-o"), (&["process", "-m=x"], "-x")] {
        let argv = v(argv);
        let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        match exec_integration(request).await.unwrap_err() {
            err @ RunnerError::BlockedFlag { argparse_tail: true, .. } => {
                assert!(err.to_string().contains("as its own word (`-c value`)"), "{argv:?}: {err}");
                let RunnerError::BlockedFlag { flag, .. } = err else { unreachable!() };
                assert_eq!(flag, entry, "{argv:?}");
            }
            other => panic!("{argv:?}: {other}"),
        }
    }
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none(), "a refused run leaves nothing behind");
    for argv in [&["lookup", "-m=x"][..], &["lookup", "--mode=b"], &["lookup", "-s", "b"]] {
        let argv = v(argv);
        let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        let ran = exec_integration(request).await.unwrap_or_else(|err| panic!("{argv:?}: {err}"));
        assert_eq!(ran.stdout_text().trim(), argv.join(" "), "{argv:?}");
    }
    // Off, the exact rule alone.
    let off = IntegrationManifest::from_value(helper(json!(false))).unwrap();
    let argv = v(&["lookup", "-s=b"]);
    let request = ExecRequest { manifest: &off, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert_eq!(exec_integration(request).await.unwrap().stdout_text().trim(), "lookup -s=b");
    // A manifest's own setup step is the host's, as with the other lists.
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert_eq!(exec_setup_step(request).await.unwrap().stdout_text().trim(), "lookup -s=b");
}

/// The audited Python `argparse` built-ins with a blocked one-letter flag
/// read older `argparse` clusters (the Click ones refuse `-m=b` themselves).
#[test]
fn the_python_argparse_builtins_turn_it_on() {
    // Each path whole and literal: the merge train's drift guard reads them
    // here, for RUNTIME_READS (pill-merge-train.mjs).
    for (name, manifest) in [
        ("adeu", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/adeu/pill-plugin.json")),
        ("burp-suite", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/burp-suite/pill-plugin.json")),
        ("citeurl", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/citeurl/pill-plugin.json")),
        ("opentimelineio", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/opentimelineio/pill-plugin.json")),
        ("prowler", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/prowler/pill-plugin.json")),
    ] {
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
        let manifest = IntegrationManifest::from_value(raw).unwrap();
        assert!(manifest.runtime.argparse_clusters(), "{name}: runtime.argparse_clusters");
        let letters: Vec<&str> = manifest.runtime.blocked_flags.iter().map(|entry| entry.flag.as_str()).filter(|flag| flag.len() == 2 && !flag.starts_with("--")).collect();
        assert!(!letters.is_empty(), "{name} blocks a one-letter flag");
        for flag in letters {
            let word = format!("-Z={}", &flag[1..]);
            assert!(passes_argparse_cluster_flag(&word, flag), "{name}: {word}");
        }
    }
}
