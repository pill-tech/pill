//! The nine security built-ins (prowler, opengrep, burp-suite, foundry,
//! betterleaks, zizmor, osv-scanner, cosign, yara-x), read as shipped: their
//! own examples run at the level they are for, the refusals their audits
//! name hold in the spellings that were found to slip past, and the
//! per-level pins (provider and subcommand lists, offline switch, registry
//! guard) are the ones audited.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_arg_substrings, check_blocked_dotted_flags, check_blocked_flags_for_tier, check_blocked_subcommands};

const READ_ONLY: CapabilityTier = CapabilityTier::ReadOnly;
const STANDARD: CapabilityTier = CapabilityTier::Standard;
const ADMIN: CapabilityTier = CapabilityTier::Admin;

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "betterleaks" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/betterleaks"),
        "burp-suite" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/burp-suite"),
        "cosign" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/cosign"),
        "foundry" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/foundry"),
        "opengrep" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/opengrep"),
        "osv-scanner" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/osv-scanner"),
        "prowler" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/prowler"),
        "trivy" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/trivy"),
        "yara-x" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/yara-x"),
        "zizmor" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zizmor"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn shipped(folder: &str) -> IntegrationManifest {
    let dir = folder_of(folder);
    let raw = std::fs::read_to_string(dir.join("pill-plugin.json")).unwrap_or_else(|err| panic!("{folder} ships: {err}"));
    let manifest = IntegrationManifest::from_json(&raw).unwrap_or_else(|err| panic!("{folder}: {err}"));
    manifest.check(Some(&dir), true).unwrap_or_else(|why| panic!("{folder} is valid as shipped: {why:?}"));
    manifest
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|w| w.to_string()).collect()
}

/// Whether a caller at `tier` is refused `argv`, by any rule the runner
/// applies before it starts the program.
fn refused_at(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = words(argv);
    check_blocked_subcommands(manifest, &argv).is_err()
        || check_blocked_flags_for_tier(manifest, tier, &argv).is_err()
        || check_blocked_arg_prefixes(manifest, &argv).is_err()
        || check_blocked_arg_substrings(manifest, &argv).is_err()
        || check_blocked_dotted_flags(manifest, &argv).is_err()
        || !manifest.runtime.tier_allows(tier, &argv)
}

/// A quick example as an agent would type it: the program dropped, quotes
/// taken off its words.
fn example_argv(example: &str) -> Vec<String> {
    example.split_whitespace().skip(1).map(|w| w.trim_matches('\'').to_string()).collect()
}

const CLIS: &[&str] = &["prowler", "opengrep", "foundry", "betterleaks", "zizmor", "osv-scanner", "cosign", "yara-x"];

#[test]
fn every_one_reads_and_passes_its_checks_as_shipped() {
    for folder in CLIS.iter().chain(&["burp-suite"]) {
        let manifest = shipped(folder);
        assert_eq!(manifest.id, format!("dev.pill.{folder}"));
        assert!(manifest.install.as_ref().is_some_and(|i| i.no_auto_update), "{folder} never updates itself");
        assert!(manifest.triggers.is_empty(), "{folder} has no triggers");
    }
}

/// Each CLI's own quick examples run at the highest level it offers, and
/// those a read-only caller is meant to have run at read-only too.
#[test]
fn their_own_examples_run() {
    let needs_standard: &[(&str, &str)] = &[("zizmor", "--fix=safe")];
    for folder in CLIS {
        let manifest = shipped(folder);
        let top = *manifest.runtime.capability_tiers.iter().max().expect("levels");
        assert!(!manifest.agent_hints.quick_examples.is_empty(), "{folder}");
        for example in &manifest.agent_hints.quick_examples {
            let argv = example_argv(example);
            let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
            assert!(!refused_at(&manifest, top, &argv), "{folder} at {top:?}: {example}");
            let standard_only = needs_standard.iter().any(|(f, word)| f == folder && example.contains(word));
            if !standard_only {
                assert!(!refused_at(&manifest, READ_ONLY, &argv), "{folder} at read-only: {example}");
            }
        }
    }
}

/// The refusals each audit names, at the level they hold at, and the
/// level above where one is lifted.
#[test]
fn the_audited_refusals_hold() {
    let cases: &[(&str, CapabilityTier, &[&str])] = &[
        // prowler: no top-level flag (the version check), no dashboard, no
        // custom checks; uploads, posts and Lambda mutelists need more.
        ("prowler", ADMIN, &["-v"]),
        ("prowler", ADMIN, &["--version"]),
        ("prowler", ADMIN, &[]),
        ("prowler", ADMIN, &["dashboard"]),
        ("prowler", ADMIN, &["aws", "-x", "./checks"]),
        ("prowler", ADMIN, &["aws", "--checks-folder=./checks"]),
        ("prowler", READ_ONLY, &["aws", "-S"]),
        ("prowler", READ_ONLY, &["aws", "--sec"]),
        ("prowler", READ_ONLY, &["aws", "--security-hub"]),
        ("prowler", READ_ONLY, &["aws", "-B", "bucket"]),
        ("prowler", READ_ONLY, &["aws", "--push-to-cloud"]),
        ("prowler", READ_ONLY, &["aws", "--slack"]),
        ("prowler", READ_ONLY, &["aws", "-w", "arn:aws:lambda:us-east-1:1:function:x"]),
        ("prowler", READ_ONLY, &["aws", "--mutelist-file", "arn:aws:lambda:us-east-1:1:function:x"]),
        ("prowler", READ_ONLY, &["aws", "--mutelist-file=mutelist.yaml"]),
        ("prowler", STANDARD, &["aws", "--fixer"]),
        // opengrep: registry rules and remote configs never, by any spelling.
        ("opengrep", STANDARD, &["scan", "--config", "p/python", "."]),
        ("opengrep", STANDARD, &["scan", "--config=p/python", "."]),
        ("opengrep", STANDARD, &["scan", "-cp/python", "."]),
        ("opengrep", STANDARD, &["scan", "--config", "auto", "."]),
        ("opengrep", STANDARD, &["scan", "--config", "https://semgrep.dev/c/p/default", "."]),
        ("opengrep", STANDARD, &["scan", "--config", "rules/imports.jsonnet", "."]),
        ("opengrep", STANDARD, &["scan", "--config", "rules/lib.LIBSONNET", "."]),
        ("opengrep", STANDARD, &["ci"]),
        ("opengrep", STANDARD, &["lsp"]),
        ("opengrep", READ_ONLY, &["scan", "--config", "./rules", "--autofix", "."]),
        // Nor a file written, nor a baseline (a worktree, and the
        // repository's own hooks run by git).
        ("opengrep", READ_ONLY, &["scan", "--config", "./rules", "--output", "f.json", "."]),
        ("opengrep", READ_ONLY, &["scan", "--config", "./rules", "-of.json", "."]),
        ("opengrep", READ_ONLY, &["scan", "--config", "./rules", "--sarif-output=f.sarif", "."]),
        ("opengrep", READ_ONLY, &["scan", "--config", "./rules", "--baseline-commit", "HEAD", "."]),
        ("opengrep", READ_ONLY, &["--config", "./rules", "."]),
        // foundry: no listener or opener at any level; keys and broadcast
        // only at admin.
        ("foundry", ADMIN, &["test", "--evm-profile"]),
        ("foundry", ADMIN, &["test", "--flamegraph"]),
        ("foundry", ADMIN, &["test", "--flamechart"]),
        ("foundry", ADMIN, &["lsp"]),
        ("foundry", STANDARD, &["script", "Deploy", "--broadcast"]),
        ("foundry", STANDARD, &["script", "Deploy", "--mnemonic-path", "m/44'/60'/0'/0/0"]),
        ("foundry", STANDARD, &["script", "Deploy", "--mnemonic-paths", "m/44'/60'/0'/0/0"]),
        ("foundry", STANDARD, &["script", "Deploy", "-l"]),
        ("foundry", STANDARD, &["create", "src/V.sol:V", "-t"]),
        ("foundry", STANDARD, &["script", "Deploy", "-i", "1"]),
        ("foundry", STANDARD, &["script", "Deploy", "--interactives", "1"]),
        ("foundry", STANDARD, &["script", "Deploy", "--azure"]),
        ("foundry", STANDARD, &["script", "Deploy", "--private-key", "0x01"]),
        ("foundry", STANDARD, &["test", "--ffi"]),
        ("foundry", STANDARD, &["script", "Deploy", "--tempo.session", "0x01"]),
        ("foundry", STANDARD, &["script", "Deploy", "--session", "--session-private-key=0x01"]),
        ("foundry", STANDARD, &["script", "Deploy", "--session-password", "x"]),
        ("foundry", READ_ONLY, &["script", "Deploy"]),
        ("foundry", READ_ONLY, &["create", "src/V.sol:V"]),
        // betterleaks: no live credential checks read-only; never revoke.
        ("betterleaks", READ_ONLY, &["fs", "-v", "."]),
        ("betterleaks", READ_ONLY, &["git", "--validate", "."]),
        ("betterleaks", READ_ONLY, &["fs", "-a", "."]),
        ("betterleaks", READ_ONLY, &["fs", "-va", "."]),
        ("betterleaks", STANDARD, &["revoke"]),
        ("betterleaks", STANDARD, &["fs", "--diagnostics", "cpu", "."]),
        // zizmor: no fixes read-only, and the call starts with `.` (a run's
        // own empty folder), the path after it; never a token on the
        // command line.
        ("zizmor", READ_ONLY, &["--fix=safe", "."]),
        ("zizmor", READ_ONLY, &[".", "--fix=safe"]),
        ("zizmor", READ_ONLY, &["octocat/hello"]),
        ("zizmor", READ_ONLY, &["/w/repo"]),
        ("zizmor", READ_ONLY, &[".github/workflows"]),
        ("zizmor", STANDARD, &["--gh-token", "ghp_x", "."]),
        ("zizmor", STANDARD, &["--lsp"]),
        // osv-scanner: both dash spellings of the listener and build flags.
        ("osv-scanner", READ_ONLY, &["scan", "source", "--call-analysis=rust", "."]),
        ("osv-scanner", READ_ONLY, &["scan", "source", "-call-analysis=rust", "."]),
        ("osv-scanner", READ_ONLY, &["scan", "source", "--experimental-plugins", "weakcreds", "."]),
        ("osv-scanner", READ_ONLY, &["scan", "source", "-x-plugins", "weakcreds", "."]),
        ("osv-scanner", STANDARD, &["scan", "source", "--serve", "."]),
        ("osv-scanner", STANDARD, &["scan", "source", "-serve", "."]),
        ("osv-scanner", STANDARD, &["scan", "source", "-port", "9000", "."]),
        ("osv-scanner", STANDARD, &["experimental-mcp"]),
        ("osv-scanner", STANDARD, &["update"]),
        ("osv-scanner", READ_ONLY, &["fix", "-M", "package.json"]),
        // cosign: signing needs standard; no browser sign-in or plain HTTP.
        ("cosign", READ_ONLY, &["sign", "ghcr.io/org/app:1.0"]),
        ("cosign", READ_ONLY, &["sign-blob", "file"]),
        ("cosign", STANDARD, &["clean", "ghcr.io/org/app:1.0"]),
        ("cosign", ADMIN, &["sign", "--fulcio-auth-flow=normal", "ghcr.io/org/app:1.0"]),
        ("cosign", ADMIN, &["verify", "--allow-insecure-registry", "ghcr.io/org/app:1.0"]),
        // yara-x: nothing that writes, read-only.
        ("yara-x", READ_ONLY, &["compile", "rules.yar", "-o", "rules.yarc"]),
        ("yara-x", READ_ONLY, &["fmt", "rules.yar"]),
    ];
    for (folder, tier, argv) in cases {
        let manifest = shipped(folder);
        assert!(refused_at(&manifest, *tier, argv), "{folder} at {tier:?} refuses {argv:?}");
        for lower in [READ_ONLY, STANDARD] {
            if lower < *tier {
                assert!(refused_at(&manifest, lower, argv), "{folder} at {lower:?} (below {tier:?}) refuses {argv:?}");
            }
        }
    }
    // Lifted a level up where the audit says so.
    let lifted: &[(&str, CapabilityTier, &[&str])] = &[
        ("prowler", STANDARD, &["aws", "--mutelist-file=mutelist.yaml"]),
        ("prowler", STANDARD, &["aws", "--security-hub"]),
        ("prowler", ADMIN, &["aws", "--fixer"]),
        ("opengrep", STANDARD, &["scan", "--config", "./rules", "--autofix", "."]),
        ("foundry", STANDARD, &["script", "Deploy"]),
        ("foundry", ADMIN, &["script", "Deploy", "--broadcast"]),
        ("betterleaks", STANDARD, &["fs", "-v", "."]),
        ("opengrep", STANDARD, &["scan", "--config", "./rules", "--output", "f.json", "."]),
        ("zizmor", STANDARD, &["--fix=safe", "."]),
        ("zizmor", STANDARD, &["octocat/hello"]),
        ("zizmor", READ_ONLY, &[".", "/w/repo", "--format=json"]),
        ("zizmor", STANDARD, &["/w/repo"]),
        ("osv-scanner", STANDARD, &["scan", "source", "-call-analysis=rust", "."]),
        ("osv-scanner", STANDARD, &["fix", "-M", "package.json"]),
        ("cosign", STANDARD, &["sign-blob", "file"]),
        ("cosign", ADMIN, &["clean", "ghcr.io/org/app:1.0"]),
        ("yara-x", STANDARD, &["compile", "rules.yar", "-o", "rules.yarc"]),
    ];
    for (folder, tier, argv) in lifted {
        assert!(!refused_at(&shipped(folder), *tier, argv), "{folder} at {tier:?} runs {argv:?}");
    }
    // Scoped short flags keep their other meaning elsewhere: `forge test -l` lists tests.
    assert!(!refused_at(&shipped("foundry"), READ_ONLY, &["test", "-l"]));
}

/// Foundry 1.11.0's Tempo session flags (`crates/cli/src/opts/tempo.rs`,
/// `crates/script/src/wallet_session.rs`): `--tempo.session` and every
/// `--session*` flag of `script` are refused below admin, in any spelling,
/// on any subcommand, and `TEMPO_SESSION_ID` never reaches a run from the
/// machine's own environment.
#[test]
fn foundry_refuses_tempo_sessions_below_admin() {
    let foundry = shipped("foundry");
    let session = [
        "--tempo.session",
        "--session",
        "--session-root",
        "--session-expires",
        "--session-scope",
        "--session-target",
        "--session-selector",
        "--session-spend-limit",
        "--session-interactive",
        "--session-private-key",
        "--session-mnemonic",
        "--session-mnemonic-passphrase",
        "--session-hd-path",
        "--session-mnemonic-index",
        "--session-keystore",
        "--session-account",
        "--session-password",
        "--session-password-file",
        "--session-ledger",
        "--session-trezor",
    ];
    for flag in session {
        let entry = foundry.runtime.blocked_flags.iter().find(|entry| entry.flag == flag).unwrap_or_else(|| panic!("{flag} is blocked"));
        assert_eq!((entry.subcommand.as_ref(), entry.tier), (None, Some(STANDARD)), "{flag}: every subcommand, below admin");
        let upper = flag.to_ascii_uppercase();
        let valued = format!("{flag}=0x01");
        // `script` and `create` are standard subcommands, so standard is where
        // refusing them proves the flag rule.
        for argv in [&["script", "Deploy", flag][..], &["script", "Deploy", "--broadcast", flag], &[flag, "script", "Deploy"], &["script", "Deploy", valued.as_str()], &["script", "Deploy", upper.as_str()], &["script", "Deploy", "--", flag], &["create", "src/V.sol:V", flag]] {
            assert!(refused_at(&foundry, STANDARD, argv), "{argv:?} at standard");
        }
        // At read_only, on subcommands read_only runs: the flag rule alone refuses them.
        for argv in [&["build", flag][..], &["test", valued.as_str()], &["build", upper.as_str()], &["test", "--", flag]] {
            assert!(check_blocked_flags_for_tier(&foundry, READ_ONLY, &words(argv)).is_err(), "{argv:?} at read_only");
            assert!(refused_at(&foundry, READ_ONLY, argv), "{argv:?} at read_only");
        }
        assert!(!refused_at(&foundry, ADMIN, &["script", "Deploy", "--broadcast", flag]), "{flag} runs at admin");
    }
    // Their neighbours are other flags: `--sessions` and `--tempo.fee-token` are not refused by these,
    // and read_only still runs `build` and `test` without them.
    assert!(!refused_at(&foundry, STANDARD, &["script", "Deploy", "--sessions"]));
    assert!(!refused_at(&foundry, STANDARD, &["script", "Deploy", "--tempo.fee-token", "PathUSD"]));
    assert!(!refused_at(&foundry, READ_ONLY, &["build"]));
    assert!(!refused_at(&foundry, READ_ONLY, &["test", "--", "--match-test", "testX"]));
    // `--tempo.session` falls back to TEMPO_SESSION_ID: a run inherits only
    // the fixed list, and the manifest sets it at no level.
    assert!(!pill_plugin::runner::PASSTHROUGH_ENV.contains(&"TEMPO_SESSION_ID"));
    assert!(!foundry.runtime.env_overrides.contains_key("TEMPO_SESSION_ID"));
    assert!(foundry.runtime.tier_runtime.is_none(), "no level pins its own environment");
}

/// opengrep reads rules only from what a call names: registry ids and
/// remote addresses are refused wherever they appear, a jsonnet file
/// (whose imports can fetch) is refused, and the registry base is pinned
/// off so a call naming no rules fails instead of fetching the default set.
#[test]
fn opengrep_ships_with_local_rules_only() {
    let opengrep = shipped("opengrep");
    for prefix in ["auto", "r2c", "p/", "r/", "s/", "git+", "http://", "https://"] {
        assert!(opengrep.runtime.blocked_arg_prefixes.iter().any(|p| p == prefix), "{prefix}");
    }
    for substring in [".jsonnet", ".libsonnet"] {
        assert!(opengrep.runtime.blocked_arg_substrings.iter().any(|s| s == substring), "{substring}");
    }
    for name in ["OPENGREP_URL", "SEMGREP_URL"] {
        assert_eq!(opengrep.runtime.env_overrides.get(name).map(String::as_str), Some("off"), "{name}");
    }
    // `validate` always downloads the registry's rule lints: refused outright.
    for argv in [&["validate", "./rules"][..], &["scan", "--validate", "--config", "./rules", "."]] {
        assert!(refused_at(&opengrep, STANDARD, argv), "{argv:?}");
    }
    for argv in [&["scan", "--config", "./rules", "--json", "."][..], &["scan", "-e", "eval(...)", "-l", "python", "."], &["scan", "--config=rules/sqli.yaml", "src/"], &["test", "./rules"]] {
        assert!(!refused_at(&opengrep, READ_ONLY, argv), "{argv:?}");
    }
}

/// The per-level lists audited against each program's own parser.
#[test]
fn the_per_level_pins_are_the_audited_ones() {
    let prowler = shipped("prowler");
    let levels = prowler.runtime.tier_subcommands.as_ref().expect("prowler lists its providers");
    let read_only = levels.read_only.as_ref().expect("read-only list");
    for tier in [STANDARD, ADMIN] {
        assert_eq!(levels.given(tier), Some(read_only.as_slice()), "prowler's providers are the same at {tier:?}");
    }
    for provider in ["aws", "azure", "gcp", "kubernetes", "m365", "microsoft365", "github", "iac", "image"] {
        assert!(read_only.contains(&words(&[provider])), "{provider}");
    }
    assert!(!read_only.contains(&words(&["dashboard"])));

    let foundry = shipped("foundry");
    let levels = foundry.runtime.tier_subcommands.as_ref().expect("forge lists its subcommands");
    assert!(levels.admin.is_none(), "admin runs whatever is not blocked");
    let read_only = levels.read_only.as_ref().unwrap();
    for sub in ["build", "test", "coverage", "inspect", "lint"] {
        assert!(read_only.contains(&words(&[sub])), "{sub}");
    }
    for sub in ["script", "create", "install", "fmt", "soldeer"] {
        assert!(!read_only.contains(&words(&[sub])), "read-only never runs {sub}");
    }

    let zizmor = shipped("zizmor");
    let pins = zizmor.runtime.tier_runtime.as_ref().expect("zizmor pins offline");
    let read_only = pins.given(READ_ONLY).expect("read-only pin");
    assert_eq!(read_only.env.get("ZIZMOR_OFFLINE").map(String::as_str), Some("true"));
    assert!(pins.given(STANDARD).is_none(), "standard may go online");
}

/// Prowler's scans run Trivy, which is told to stay quiet as the Trivy
/// built-in is.
#[test]
fn prowler_keeps_trivy_quiet() {
    let prowler = shipped("prowler");
    let trivy = shipped("trivy");
    for name in ["TRIVY_DISABLE_TELEMETRY", "TRIVY_SKIP_VERSION_CHECK"] {
        assert_eq!(prowler.runtime.env_overrides.get(name), trivy.runtime.env_overrides.get(name), "{name}");
        assert_eq!(prowler.runtime.env_overrides.get(name).map(String::as_str), Some("true"), "{name}");
    }
}
