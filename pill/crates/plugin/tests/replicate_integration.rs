//! Replicate (`dev.pill.replicate`): the official `replicate/cli` at v0.8.0,
//! built by Replicate's own Homebrew tap (`replicate/tap/replicate`), as
//! shipped under `plugins/integrations/replicate/`
//! (`itm_01M9RP63RWPTJ1Q4TFW6EHG4R0`).
//!
//! These tests hold the manifest to its audit: the token never lands in a
//! file (`auth` blocked), nothing is cloned and run through a shell
//! (`scaffold` blocked), no browser opens and no model-chosen URL is
//! fetched or written (`--web`, `--save`, `--output-directory` blocked),
//! and, since Replicate tokens are unscoped, the access levels are the
//! only fence on what is billed. The live-binary checks (each allowlisted
//! command against the API, exit codes, the Linuxbrew install) ran in
//! boat.dev sandboxes and are recorded in the integration's AUDIT.md.

use std::path::Path;

use pill_plugin::installer::{build_manifest_install_plan, InstallPlan, InstallStrategy, PlatformTarget};
use pill_plugin::integration::{CapabilityTier, IntegrationManifest, OsKind};
use pill_plugin::runner::{check_blocked_flags, check_blocked_subcommands, RunnerError};

const FOLDER: &str = "replicate";

/// What Read-only may run: inspection only, nothing created or billed.
const READS: &[&[&str]] = &[
    &["account", "current", "--json"],
    &["hardware", "list", "--json"],
    &["model", "list"],
    &["model", "show", "black-forest-labs/flux-schnell", "--json"],
    &["model", "schema", "black-forest-labs/flux-schnell", "--json"],
    &["prediction", "list", "--json"],
    &["prediction", "show", "abc123", "--json"],
    &["training", "show", "abc123", "--json"],
    &["deployments", "list", "--json"],
    &["deployments", "show", "acme/text-to-image"],
    &["deployments", "schema", "acme/text-to-image", "--json"],
];

/// Billed runs: Standard and up. `model run` is upstream's other name for
/// `prediction create`, the same billed run.
const RUNS: &[&[&str]] = &[
    &["run", "black-forest-labs/flux-schnell", "prompt=a lighthouse"],
    &["stream", "meta/meta-llama-3-8b-instruct", "prompt=hi"],
    &["prediction", "create", "black-forest-labs/flux-schnell", "prompt=hi", "--no-wait", "--json"],
    &["model", "run", "acme/new-model", "prompt=hi"],
];

/// Training, new models and deployments: Admin only.
const ADMIN: &[&[&str]] = &[
    &["train", "acme/base", "--destination", "acme/tuned", "data=@train.zip"],
    &["training", "create", "acme/base", "-d", "acme/tuned"],
    &["model", "create", "acme/new-model", "--hardware", "gpu-a100-large"],
    &["model", "create", "acme/new-model", "--public"],
    &["deployments", "create", "acme/x", "--model", "acme/m", "--hardware", "gpu-t4", "--min-instances", "1"],
    &["deployments", "update", "acme/x", "--min-instances", "3"],
];

fn load() -> IntegrationManifest {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/replicate/pill-plugin.json");
    let text = std::fs::read_to_string(path).expect("the manifest ships");
    IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{FOLDER}: {err}"))
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn blocked(manifest: &IntegrationManifest, argv: &[&str]) -> bool {
    matches!(check_blocked_subcommands(manifest, &strings(argv)), Err(RunnerError::Blocked { .. }))
}

fn refused_flag(manifest: &IntegrationManifest, argv: &[&str]) -> Option<String> {
    match check_blocked_flags(manifest, &strings(argv)) {
        Ok(()) => None,
        Err(RunnerError::BlockedFlag { subcommand: None, flag, .. }) => Some(flag),
        Err(other) => panic!("{argv:?}: unexpected {other:?}"),
    }
}

#[test]
fn the_manifest_passes_the_rust_validator_and_round_trips() {
    let manifest = load();
    assert_eq!(manifest.check(None, true), Ok(()));
    assert_eq!(manifest.id, "dev.pill.replicate");
    assert!(manifest.built_in);
    let again: IntegrationManifest = serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest, "what is read is what is written");
}

/// v0.8.0 ships no binaries: Replicate's own tap builds the tag, and the
/// install is refused unless the program reports exactly 0.8.0.
#[test]
fn it_installs_from_replicates_own_tap_at_exactly_0_8_0() {
    let manifest = load();
    let install = manifest.install.as_ref().expect("an install");
    assert_eq!(install.strategy, InstallStrategy::BrewFallback);
    assert_eq!(install.package_spec.as_deref(), Some("replicate/tap/replicate"));
    assert_eq!(install.version.as_deref(), Some("0.8.0"));
    assert!(install.no_auto_update);
    let root = std::env::temp_dir();
    for target in [PlatformTarget::DarwinArm64, PlatformTarget::LinuxX86_64] {
        match build_manifest_install_plan(&manifest, target, &root, true).unwrap() {
            InstallPlan::Command { argv, expected_version, .. } => {
                assert_eq!(argv, strings(&["brew", "install", "--formula", "replicate/tap/replicate"]), "{target:?}");
                assert_eq!(expected_version, "0.8.0");
            }
            other => panic!("{target:?}: {other:?}"),
        }
    }
}

/// `auth login` writes the token to a 0644 file; `scaffold` clones a
/// starter repo and runs npm/pip through `/bin/sh -c`. Cobra's prefix
/// matching is off, so no abbreviation reaches either.
#[test]
fn auth_and_scaffold_are_refused_however_they_are_written() {
    let manifest = load();
    for argv in [
        &["auth"][..],
        &["auth", "login", "--token-stdin"],
        &["AUTH", "login"],
        &["--json=true", "auth", "login"],
        &["scaffold", "abc123"],
        &["scaffold", "https://replicate.com/p/abc123", "out", "--template=python"],
        &["Scaffold", "abc123", "-t", "node"],
    ] {
        assert!(blocked(&manifest, argv), "{argv:?} is blocked");
    }
    for argv in READS.iter().chain(RUNS).chain(ADMIN) {
        assert!(!blocked(&manifest, argv), "{argv:?} is not a blocked subcommand");
    }
}

/// `--web` opens a browser; `--save` fetches whatever URLs a model's output
/// holds; `--output-directory` lets it write them anywhere.
#[test]
fn web_save_and_output_directory_are_refused_on_every_call() {
    let manifest = load();
    for (argv, flag) in [
        (&["run", "acme/m", "prompt=hi", "--save"][..], "--save"),
        (&["run", "acme/m", "--save=true"], "--save"),
        (&["stream", "acme/m", "--output-directory", "/home/u/.ssh"], "--output-directory"),
        (&["prediction", "create", "acme/m", "--output-directory=/tmp/x"], "--output-directory"),
        // Both: refused by the first rule in the manifest's order.
        (&["prediction", "create", "acme/m", "--output-directory=/tmp/x", "--save"], "--save"),
        (&["model", "show", "acme/m", "--web"], "--web"),
        (&["deployments", "show", "acme/x", "--web=false"], "--web"),
        (&["hardware", "list", "--WEB"], "--web"),
        (&["--web", "account", "current"], "--web"),
    ] {
        let refused = refused_flag(&manifest, argv).unwrap_or_else(|| panic!("{argv:?} is refused"));
        assert_eq!(refused, flag, "{argv:?}");
    }
    for argv in [&["run", "acme/m", "prompt=hi", "--json", "--no-wait"][..], &["run", "acme/m", "-w"], &["stream", "acme/m", "--no-stream"], &["model", "schema", "acme/m", "--json"], &["train", "a/b", "-d", "a/c", "--separator", ":"]] {
        assert_eq!(refused_flag(&manifest, argv), None, "{argv:?} passes");
    }
}

/// Replicate tokens are unscoped, so the levels are the only fence on what
/// is billed: Read-only inspects, Standard also runs predictions, and only
/// Admin trains, creates models or deploys.
#[test]
fn the_levels_fence_what_is_billed() {
    let manifest = load();
    let runtime = &manifest.runtime;
    assert_eq!(runtime.capability_tiers, vec![CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin]);
    for argv in READS {
        for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard, CapabilityTier::Admin] {
            assert!(runtime.tier_allows(tier, &strings(argv)), "{tier:?} may run {argv:?}");
        }
    }
    for argv in RUNS {
        assert!(!runtime.tier_allows(CapabilityTier::ReadOnly, &strings(argv)), "Read-only never runs {argv:?}");
        assert!(runtime.tier_allows(CapabilityTier::Standard, &strings(argv)), "Standard runs {argv:?}");
        assert!(runtime.tier_allows(CapabilityTier::Admin, &strings(argv)), "Admin runs {argv:?}");
    }
    for argv in ADMIN {
        assert!(!runtime.tier_allows(CapabilityTier::ReadOnly, &strings(argv)), "Read-only never runs {argv:?}");
        assert!(!runtime.tier_allows(CapabilityTier::Standard, &strings(argv)), "Standard never runs {argv:?}");
        assert!(runtime.tier_allows(CapabilityTier::Admin, &strings(argv)), "Admin runs {argv:?}");
    }
    // Cobra's aliases, a flag that hides where the subcommand starts, and
    // nothing at all are refused at the listed levels: agents use the
    // canonical names.
    for argv in [&["models", "list"][..], &["m", "show", "a/b"], &["p", "create", "a/b"], &["predictions", "new", "a/b"], &["prediction", "run", "a/b"], &["d", "create", "x"], &["hw", "list"], &["model", "view", "a/b"], &["account"], &["--json", "model", "list"], &["--", "model", "list"], &[]] {
        assert!(!runtime.tier_allows(CapabilityTier::ReadOnly, &strings(argv)), "Read-only refuses {argv:?}");
        assert!(!runtime.tier_allows(CapabilityTier::Standard, &strings(argv)), "Standard refuses {argv:?}");
    }
    // `training list` has no `--json` and no non-TTY branch at v0.8.0: it
    // always starts the interactive table, which opens /dev/tty, so it can
    // return nothing under Pill. `training show <id> --json` stays.
    for argv in [&["training", "list"][..], &["training", "list", "--json"]] {
        assert!(!runtime.tier_allows(CapabilityTier::ReadOnly, &strings(argv)), "Read-only refuses {argv:?}");
        assert!(!runtime.tier_allows(CapabilityTier::Standard, &strings(argv)), "Standard refuses {argv:?}");
    }
}

/// The token comes from the profile's secret alone; setup proves it with a
/// read that fails on a bad one; Homebrew means no Windows; and the
/// network list is the API and its streams.
#[test]
fn the_token_setup_check_platforms_and_hosts_are_as_audited() {
    let manifest = load();
    let secrets = &manifest.auth.secrets;
    assert_eq!(secrets.len(), 1);
    assert_eq!(secrets[0].env, "REPLICATE_API_TOKEN");
    assert_eq!(manifest.auth.test_args, strings(&["account", "current", "--json"]));
    assert!(runtime_allows_setup_check(&manifest), "the setup check is a Read-only command");
    assert!(manifest.runtime.env_overrides.is_empty(), "no override is needed, and REPLICATE_BASE_URL could only be set to a host");
    assert!(!manifest.runtime.os_support.contains(&OsKind::Windows), "{:?}", manifest.runtime.os_support);
    let network = &manifest.permissions.network;
    assert!(network.iter().any(|h| h == "api.replicate.com"), "{network:?}");
    assert!(!network.iter().any(|h| h.contains("replicate.delivery") || h.contains("github.com")), "--save and scaffold are blocked: {network:?}");
}

fn runtime_allows_setup_check(manifest: &IntegrationManifest) -> bool {
    manifest.runtime.tier_allows(CapabilityTier::ReadOnly, &manifest.auth.test_args)
}
