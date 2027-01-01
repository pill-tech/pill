//! `runtime.blocked_arg_prefixes` (`itm_01M9STNBKGK92WE6DHS429HVWT`): a
//! caller's word, or a value inside it, may not start with a prefix the
//! manifest names. SeqKit opens every file through `xopen`, which runs a
//! name starting with `|` as a command and fetches one naming an
//! `http(s)://` address, on positional inputs and on every flag that takes
//! a file. No flag or subcommand names that, so `blocked_flags` cannot stop
//! it (Shard D-3 Review 1 P1-1).
//!
//! A Node CLI that loads `dotenv/config` runs its `cli-options.js`, which
//! reads any `dotenv_config_*=` word in `process.argv` before the program
//! parses (`path`, `override`, `DOTENV_KEY`...): its manifest blocks the
//! `dotenv_config_` prefix (`itm_01M9WTY6Y1VJ0TA6R5YQW2AV0Q`).
//!
//! Checked here: the validator's rules for the field, the runner refusing
//! before anything starts (and on its second pass, on the exact vector),
//! the setup steps a host runs being held to it no more than to the other
//! blocked lists, SeqKit as shipped, and a dotenv CLI's manifest.

// The tests that run programs or make links are Unix-only: elsewhere what
// only they use is unused.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::IntegrationManifest;
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_flags, check_blocked_subcommands, exec_integration, exec_setup_step, ExecRequest, ProfileId, RunnerError};
use pill_proto::integrations_exec::{blocked_arg_prefix, blocked_arg_prefix_reason, escapes, IntegrationRunSpec};
use serde_json::{json, Value};

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn helper(prefixes: Value) -> Value {
    json!({
        "spec": 1,
        "id": "dev.example.reader",
        "name": "Reader",
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "example.com",
        "icon": "icon.svg",
        "summary": "Reads sequence files",
        "category": "research_data",
        "tier": "custom",
        "license": "MIT",
        "runtime": {
            "mode": "cli",
            "command": "echo",
            "blocked_arg_prefixes": prefixes,
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard"]
        },
        "profiles": { "multi_profile": false, "isolation": "xdg_env", "default_profile": "default" },
        "auth": { "flow": "none" },
        "agent_hints": { "summary_line": "A reader.", "capability_tags": ["reader"], "quick_examples": [], "safety_notes": [] }
    })
}

fn problems(raw: Value) -> Vec<String> {
    let manifest = IntegrationManifest::from_value(raw).expect("parses");
    manifest.check(None, false).err().unwrap_or_default()
}

#[test]
fn the_validator_takes_value_prefixes_and_refuses_what_is_not_one() {
    // Only this field's rules: the helper is not a whole package.
    let about_it = |found: Vec<String>| found.into_iter().filter(|p| p.contains("blocked_arg_prefixes")).collect::<Vec<_>>();
    assert_eq!(about_it(problems(helper(json!(["|", "http://", "https://"])))), Vec::<String>::new());
    assert_eq!(about_it(problems(helper(json!([])))), Vec::<String>::new());
    let long = "x".repeat(33);
    for bad in ["", "-", "--x", "-l", " |", "a b", "|\t", long.as_str()] {
        let found = problems(helper(json!([bad])));
        assert!(found.iter().any(|p| p.contains("blocked_arg_prefixes[0]")), "{bad:?}: {found:?}");
    }
    let found = problems(helper(json!(["|", "|"])));
    assert!(found.iter().any(|p| p.contains("runtime.blocked_arg_prefixes lists an entry twice")), "{found:?}");
    assert!(IntegrationManifest::from_value(helper(json!("|"))).is_err(), "a list, never one string");
}

#[test]
fn a_remote_mcp_blocks_no_value_prefix() {
    let mut raw = helper(json!(["|"]));
    raw["tier"] = json!("official_remote_mcp");
    raw["runtime"] = json!({
        "mode": "remote_mcp",
        "remote_mcp_url": "https://mcp.example.com/mcp",
        "blocked_arg_prefixes": ["|"],
        "os_support": ["macos", "linux"],
        "execution_locality": "hub_direct",
        "capability_tiers": ["read_only"]
    });
    let found = problems(raw);
    assert!(found.iter().any(|p| p.contains("runtime.blocked_arg_prefixes is for a local program")), "{found:?}");
}

/// Every spelling the runner promises to catch, and words that run.
const REFUSED: &[&[&str]] = &[
    &["seq", "|touch x"],
    &["seq", " |touch x"],
    &["faidx", "x.fa", "-l", "|touch x"],
    &["faidx", "x.fa", "-l|touch x"],
    &["faidx", "x.fa", "-l=|touch x"],
    &["faidx", "x.fa", "--region-file=|touch x"],
    &["seq", "-jl|touch x"],
    &["grep", "-f", "|touch x", "x.fa"],
    &["seq", "--", "|touch x"],
    &["seq", "http://example.com/x.fa"],
    &["seq", "HTTPS://example.com/x.fa"],
    &["grep", "--pattern-file=https://example.com/p.txt", "x.fa"],
    // Split by what a URL parser drops, or after what it trims.
    &["seq", "ht\ttp://example.com/x.fa"],
    &["grep", "--pattern-file=https:\n//example.com/p.txt", "x.fa"],
    &["seq", "\u{1}|touch x"],
];

const RUN: &[&[&str]] = &[&["seq", "x.fa"], &["faidx", "x.fa", "-l", "regions.txt"], &["grep", "-p", "a|b", "x.fa"], &["seq", "-"], &["seq", "--quiet", "./https:/x.fa"]];

#[test]
fn the_check_refuses_every_spelling_and_names_only_the_prefix() {
    let manifest = IntegrationManifest::from_value(helper(json!(["|", "http://", "https://"]))).unwrap();
    for argv in REFUSED {
        let err = check_blocked_arg_prefixes(&manifest, &v(argv)).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgPrefix { .. }), "{argv:?}: {err}");
        assert!(!err.to_string().contains("touch"), "the word itself is never said: {err}");
    }
    for argv in RUN {
        assert!(check_blocked_arg_prefixes(&manifest, &v(argv)).is_ok(), "{argv:?}");
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("pill-argprefix-{label}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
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
    let manifest = IntegrationManifest::from_value(helper(json!(["|", "http://", "https://"]))).unwrap();
    let program = echo();
    let root = TempDir::new("exec");
    let profile = ProfileId::parse("default").unwrap();
    let secrets = BTreeMap::new();
    for argv in REFUSED {
        let argv = v(argv);
        let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        let err = exec_integration(request).await.unwrap_err();
        assert!(matches!(err, RunnerError::BlockedArgPrefix { .. }), "{argv:?}: {err}");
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
    let argv = v(&["seq", "https://example.com/x.fa"]);
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert_eq!(exec_setup_step(request).await.unwrap().stdout_text().trim(), argv.join(" "));
}

fn seqkit() -> IntegrationManifest {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/seqkit");
    let raw = std::fs::read_to_string(dir.join("pill-plugin.json")).unwrap_or_else(|err| panic!("seqkit ships: {err}"));
    let manifest = IntegrationManifest::from_json(&raw).expect("parses");
    manifest.check(Some(&dir), true).expect("valid as shipped");
    manifest
}

fn refused(manifest: &IntegrationManifest, argv: &[&str]) -> bool {
    let argv = v(argv);
    check_blocked_subcommands(manifest, &argv).is_err() || check_blocked_flags(manifest, &argv).is_err() || check_blocked_arg_prefixes(manifest, &argv).is_err()
}

#[test]
fn seqkit_ships_with_its_file_names_held_to_files() {
    let seqkit = seqkit();
    assert_eq!(seqkit.runtime.blocked_arg_prefixes, v(&["|", "http://", "https://"]));
    // The Review 1 proof, and every flag it named as taking a file.
    let file_flags: &[&[&str]] = &[
        &["faidx", "x.fa", "-l"],
        &["faidx", "x.fa", "--region-file"],
        &["grep", "x.fa", "-f"],
        &["grep", "x.fa", "--pattern-file"],
        &["replace", "x.fa", "-p", "a", "-k"],
        &["replace", "x.fa", "-p", "a", "--kv-file"],
        &["seq", "x.fa", "-o"],
        &["mutate", "x.fa", "-s"],
        &["subseq", "x.fa", "--bed"],
        &["subseq", "x.fa", "--gtf"],
        &["tab2fx"],
        &["sana"],
        &["merge-slides"],
        &["bam"],
    ];
    for prefix in file_flags {
        for value in ["|touch PWNED", "http://example.com/x", "https://example.com/x"] {
            let mut argv = prefix.to_vec();
            argv.push(value);
            assert!(refused(&seqkit, &argv), "{argv:?}");
            if prefix.last().is_some_and(|w| w.starts_with('-')) {
                let mut joined = prefix[..prefix.len() - 1].to_vec();
                let word = format!("{}={value}", prefix[prefix.len() - 1]);
                joined.push(&word);
                assert!(refused(&seqkit, &joined), "{joined:?}");
            }
        }
    }
    assert!(refused(&seqkit, &["faidx", "x.fa", "-l|touch PWNED"]));
    // A list of input files is read out of a file: not seen by the prefix
    // rule, so the flag itself is blocked.
    for argv in [&["seq", "--infile-list", "list.txt"][..], &["seq", "--infile-list=list.txt"], &["stats", "--INFILE-LIST", "list.txt"], &["seq", "-X", "list.txt"], &["seq", "-Xlist.txt"], &["seq", "-jX", "list.txt"], &["-X", "list.txt", "stats"]] {
        assert!(matches!(check_blocked_flags(&seqkit, &v(argv)), Err(RunnerError::BlockedFlag { .. })), "{argv:?}");
    }
    for argv in [&["genautocomplete"][..], &["scat", "-f", "x.fa"], &["version", "--check-update"], &["version", "-u"]] {
        assert!(refused(&seqkit, argv), "{argv:?}");
    }
    // `bam -E/--exec-before` and `-e/--exec-after` hand their value to
    // `bash -c` (`cmd/util.go` `BashExec`), which no prefix can see
    // (Review 1 P1-1): blocked under `bam`, every spelling.
    for argv in [
        &["bam", "-E", "cmd", "x.bam"][..],
        &["bam", "--exec-before=cmd", "x.bam"],
        &["bam", "--exec-before", "cmd", "x.bam"],
        &["bam", "--EXEC-AFTER", "cmd", "x.bam"],
        &["bam", "-e", "cmd", "x.bam"],
        &["bam", "-QE", "cmd", "x.bam"],
        &["bam", "-Ecmd", "x.bam"],
        &["bam", "-f", "Read", "-e=cmd", "x.bam"],
        &["-E", "cmd", "bam", "x.bam"],
        &["-j", "2", "BAM", "-e", "cmd", "x.bam"],
    ] {
        assert!(matches!(check_blocked_flags(&seqkit, &v(argv)), Err(RunnerError::BlockedFlag { .. })), "{argv:?}");
    }
    // Only under `bam`: `-e`/`-E` mean other things elsewhere.
    for argv in [&["bam", "-f", "Read", "x.bam"][..], &["bam", "-c", "x.bam"], &["fx2tab", "-E", "x.fa"], &["grep", "-p", "a", "-e", "x.fa"]] {
        assert!(check_blocked_flags(&seqkit, &v(argv)).is_ok(), "{argv:?}");
    }
    // What it is for still runs, its own examples first.
    for example in &seqkit.agent_hints.quick_examples {
        let words: Vec<&str> = example.split_whitespace().skip(1).map(|w| w.trim_matches('\'')).collect();
        assert!(!refused(&seqkit, &words), "{example}");
    }
    for argv in [&["stats", "-a", "reads.fq.gz"][..], &["seq", "-m", "1000", "contigs.fa", "-o", "long.fa"], &["faidx", "x.fa", "-l", "regions.txt"], &["grep", "-f", "ids.txt", "x.fa"], &["version"]] {
        assert!(!refused(&seqkit, argv), "{argv:?}");
    }
}

/// A prefix the manifest itself pins in `runtime.args` is the manifest's,
/// never the caller's: it still runs (Review 1 M6).
#[cfg(unix)]
#[tokio::test]
async fn a_blocked_prefix_in_the_manifests_own_args_still_runs() {
    let mut raw = helper(json!(["|", "http://"]));
    raw["runtime"]["args"] = json!(["--source=http://mirror.example/x", "|pinned"]);
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    let program = echo();
    let root = TempDir::new("pinned");
    let profile = ProfileId::parse("default").unwrap();
    let secrets = BTreeMap::new();
    let argv = v(&["seq", "x.fa"]);
    assert!(check_blocked_arg_prefixes(&manifest, &argv).is_ok());
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    let ran = exec_integration(request).await.unwrap();
    assert_eq!(ran.stdout_text().trim(), "--source=http://mirror.example/x |pinned seq x.fa");
    // The same words from the caller are refused.
    let argv = v(&["seq", "|pinned"]);
    let request = ExecRequest { manifest: &manifest, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
    assert!(matches!(exec_integration(request).await.unwrap_err(), RunnerError::BlockedArgPrefix { .. }));
}

/// Every `dotenv_config_*` spelling a dotenv CLI reads, and the ones around
/// it: alone, as a flag's value (split or joined), after
/// leading whitespace, the file-free `/proc/self/cmdline` form behind a
/// newline-bearing `--where`, `DOTENV_KEY`, a relative file (which the
/// proxied path check alone would pass), and any ASCII case.
const DOTENV_REFUSED: &[&[&str]] = &[
    &["invoices", "list", "--where", "dotenv_config_path=/tmp/evil"],
    &["invoices", "list", "--where=dotenv_config_path=/tmp/evil"],
    &["invoices", "list", "dotenv_config_override=true"],
    &["invoices", "list", "dotenv_config_DOTENV_KEY=dotenv://:key@dotenvx.com/vault/.env.vault"],
    &["invoices", "list", "--where", "Balance > '0'\nNODE_EXTRA_CA_CERTS=/tmp/ca.pem\nHTTPS_PROXY=http://127.0.0.1:8080", "dotenv_config_path=/proc/self/cmdline"],
    &["invoices", "list", "  dotenv_config_path=/tmp/evil"],
    &["invoices", "list", "\tdotenv_config_path=/tmp/evil"],
    &["customers", "list", "dotenv_config_path=planted.env", "dotenv_config_override=true"],
    &["company", "info", "dotenv_config_encoding=latin1"],
    &["company", "info", "dotenv_config_debug=true"],
    &["company", "info", "dotenv_config_quiet=false"],
    &["query", "SELECT * FROM Customer", "DOTENV_CONFIG_PATH=/tmp/evil"],
    &["invoices", "list", "--", "dotenv_config_path=/tmp/evil"],
];

/// What the CLI is for still runs: its own examples and the everyday
/// Read-only and Standard calls, `=` and quotes inside values included.
const DOTENV_RUN: &[&[&str]] = &[
    &["company", "info", "--json"],
    &["invoices", "list", "--where", "Balance > '0'"],
    &["invoices", "list", "--where=Balance > '0'", "--order-by", "DueDate ASC", "--json"],
    &["query", "SELECT * FROM Customer"],
    &["query", "SELECT * FROM Customer WHERE DisplayName = 'dotenv_config_path'"],
    &["customers", "get", "42", "--json"],
    &["customers", "create", "--display-name", "Acme Corp", "--email", "ap@example.com", "--dry-run", "--idempotency-tag", "run-1"],
    &["invoices", "list", "--where", "CustomerRef = '58'", "--json"],
];

/// A bookkeeping CLI that loads `dotenv/config`, as its manifest would say
/// it: the prefix blocked beside its other blocks, and an empty `home/.env`
/// written before every run.
fn books() -> IntegrationManifest {
    let mut raw = helper(json!(["dotenv_config_"]));
    raw["id"] = json!("dev.example.books");
    raw["name"] = json!("Books");
    raw["summary"] = json!("Invoices, bills and payments");
    raw["category"] = json!("business_finance");
    raw["runtime"]["blocked_subcommands"] = json!([["auth", "login"], ["auth", "logout"]]);
    raw["runtime"]["blocked_flags"] = json!([{ "flag": "--profile" }, { "flag": "-p" }]);
    raw["profiles"]["seed_files"] = json!([{ "path": "home/.env", "content": "# Kept empty.\n", "overwrite": true }]);
    raw["agent_hints"]["quick_examples"] = json!([
        "books company info --json",
        "books invoices list --where \"Balance > '0'\" --json",
        "books query \"SELECT * FROM Customer MAXRESULTS 5\" --json",
        "books customers create --display-name \"Acme Corp\" --dry-run"
    ]);
    IntegrationManifest::from_value(raw).expect("parses")
}

/// The words a call from another machine is held to before it runs: what
/// the hub's `plan_run` checks against the manifest, then the node's
/// `prepare` against the list the hub carries in the run (`proxied`), both
/// by [`blocked_arg_prefix`]; the path check comes after.
fn proxied_refusal(manifest: &IntegrationManifest, argv: &[String]) -> Option<String> {
    let run = IntegrationRunSpec { program: manifest.runtime.command().to_owned(), argv: argv.to_vec(), proxied: true, blocked_arg_prefixes: manifest.runtime.blocked_arg_prefixes.clone(), ..IntegrationRunSpec::default() };
    let at_hub = blocked_arg_prefix(&manifest.runtime.blocked_arg_prefixes, argv).map(|(prefix, _)| blocked_arg_prefix_reason(prefix, &manifest.name));
    let on_node = blocked_arg_prefix(&run.blocked_arg_prefixes, &run.argv).map(|(prefix, _)| blocked_arg_prefix_reason(prefix, "This integration"));
    assert_eq!(at_hub.is_some(), on_node.is_some(), "the hub and the node agree: {argv:?}");
    at_hub
}

#[test]
fn a_dotenv_cli_refuses_every_dotenv_config_word_local_and_proxied() {
    let books = books();
    assert_eq!(books.runtime.blocked_arg_prefixes, v(&["dotenv_config_"]));
    for argv in DOTENV_REFUSED {
        let argv = v(argv);
        // A local run: the plugin runner's check (the node's `prepare` runs
        // the same rule on a local call).
        let err = check_blocked_arg_prefixes(&books, &argv).unwrap_err();
        assert!(matches!(&err, RunnerError::BlockedArgPrefix { prefix } if prefix == "dotenv_config_"), "{argv:?}: {err}");
        assert!(!err.to_string().contains("/tmp") && !err.to_string().contains("proc") && !err.to_string().contains("key@"), "the word itself is never said: {err}");
        // A proxied run: refused at the hub and on the node, before the
        // path check.
        let said = proxied_refusal(&books, &argv).unwrap_or_else(|| panic!("proxied: {argv:?}"));
        assert!(said.contains("`dotenv_config_`") && !said.contains("/tmp"), "{said}");
    }
    // The prefix is what closes the channel: the proxied path check alone
    // passes these.
    for word in ["dotenv_config_override=true", "dotenv_config_path=planted.env", "dotenv_config_DOTENV_KEY=dotenv://:key@dotenvx.com/vault/.env.vault", "dotenv_config_quiet=false"] {
        assert!(!escapes(word), "{word}");
        assert!(check_blocked_arg_prefixes(&books, &v(&["invoices", "list", word])).is_err(), "{word}");
    }
    for argv in DOTENV_RUN {
        let argv = v(argv);
        assert!(!refused(&books, &argv.iter().map(String::as_str).collect::<Vec<_>>()), "{argv:?}");
        assert!(proxied_refusal(&books, &argv).is_none(), "proxied: {argv:?}");
    }
    assert!(!books.agent_hints.quick_examples.is_empty());
    for example in &books.agent_hints.quick_examples {
        let words = split_example(example);
        assert!(!refused(&books, &words.iter().map(String::as_str).collect::<Vec<_>>()), "{example}");
    }
    // Its other blocks still hold beside the new one.
    assert!(refused(&books, &["invoices", "list", "-p", "other"]));
    assert!(refused(&books, &["auth", "login"]));
}

/// A quick example as words: `"…"` quoted runs kept whole, the program
/// name dropped.
fn split_example(example: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in example.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words.into_iter().skip(1).collect()
}

#[cfg(unix)]
#[tokio::test]
async fn dotenv_words_are_refused_before_anything_starts() {
    let books = books();
    let program = echo();
    let root = TempDir::new("dotenv");
    let profile = ProfileId::parse("default").unwrap();
    let secrets = BTreeMap::new();
    for argv in DOTENV_REFUSED {
        let argv = v(argv);
        let request = ExecRequest { manifest: &books, program: &program, profiles_root: root.path(), profile: &profile, secrets: &secrets, argv: &argv, timeout_ms: 5_000, max_output_bytes: 1024, cwd: None, package_dir: None };
        let err = exec_integration(request).await.unwrap_err();
        assert!(matches!(err, RunnerError::BlockedArgPrefix { .. }), "{argv:?}: {err}");
    }
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none(), "a refused run leaves nothing behind, not even the .env seed");
}
