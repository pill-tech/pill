//! Wave 2D (`itm_01MAC8QPN9C5D3EY5ESMD1YE00`): the macOS audit's fixes as
//! the manifests and the install planner hold them. The node's own halves
//! (Homebrew's list held to the pin as a floor, `cargo +stable`, a missing
//! script interpreter, Pill Node's macOS permission words) are tested in
//! `crates/node/src/integrations/{prereqs,local_permission}.rs`.

use std::path::{Path, PathBuf};

use pill_plugin::installer::{build_manifest_install_plan, InstallPlan, InstallStrategy, PlatformTarget, VersionCheck};
use pill_plugin::integration::{AuthFlow, IntegrationManifest, OsPermission};
use serde_json::Value;

const INSTALL_ROOT: &str = "/opt/pill/installs";

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "apple-calendar" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/apple-calendar/pill-plugin.json"),
        "apple-reminders" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/apple-reminders/pill-plugin.json"),
        "diff-pdf" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/diff-pdf/pill-plugin.json"),
        "imessage" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/imessage/pill-plugin.json"),
        "qpdf" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/qpdf/pill-plugin.json"),
        "tesseract-ocr" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/tesseract-ocr/pill-plugin.json"),
        "wp-cli" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wp-cli/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn shipped_text(folder: &str) -> String {
    let path = manifest_of(folder);
    std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

fn shipped(folder: &str) -> IntegrationManifest {
    IntegrationManifest::from_json(&shipped_text(folder)).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

/// Reminders is its own pane of Privacy & Security: the vocabulary, the
/// schema and Apple Reminders' manifest all say so.
#[test]
fn reminders_is_an_os_permission_apple_reminders_declares() {
    let reminders: OsPermission = serde_json::from_value(Value::from("reminders")).unwrap();
    assert_eq!(reminders, OsPermission::Reminders);
    assert_eq!(serde_json::to_value(OsPermission::Reminders).unwrap(), Value::from("reminders"));

    let schema: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plugins/pill-plugin.schema.json")).unwrap()).unwrap();
    let words: Vec<&str> = schema["$defs"]["os_permission"]["enum"].as_array().or_else(|| schema["definitions"]["os_permission"]["enum"].as_array()).expect("the schema's os_permission").iter().filter_map(Value::as_str).collect();
    assert!(words.contains(&"reminders"), "{words:?}");
    for word in &words {
        assert!(serde_json::from_value::<OsPermission>(Value::from(*word)).is_ok(), "the schema's {word} is one the manifest reads");
    }

    let manifest = shipped("apple-reminders");
    assert_eq!(manifest.permissions.os_permissions, vec![OsPermission::Reminders], "EventKit's Reminders access, declared");
    assert_eq!(manifest.auth.flow, Some(AuthFlow::LocalPermission));
    assert!(!manifest.auth.os_permissions.is_empty());
    assert_eq!(manifest.check(None, true), Ok(()));
}

/// Calendars and Messages declare the panes their checks need.
#[test]
fn calendar_and_messages_declare_their_panes() {
    let calendar = shipped("apple-calendar");
    assert_eq!(calendar.permissions.os_permissions, vec![OsPermission::Calendars]);
    assert_eq!(calendar.auth.flow, Some(AuthFlow::LocalPermission));
    let messages = shipped("imessage");
    assert!(messages.permissions.os_permissions.contains(&OsPermission::FullDiskAccess));
    assert_eq!(messages.auth.flow, Some(AuthFlow::LocalPermission));
}

/// The Homebrew built-ins plan `brew install --formula <formula>` with
/// their pin as the version the node holds Homebrew's own list to (the
/// oldest release taken): the plan is unchanged, so an older hub and a new
/// node agree.
#[test]
fn the_homebrew_built_ins_plan_their_formula_and_pin() {
    for (folder, formula, pin) in [("qpdf", "qpdf", "12.4.4"), ("tesseract-ocr", "tesseract", "5.5.5"), ("diff-pdf", "diff-pdf", "0.5.3")] {
        let manifest = shipped(folder);
        let install = manifest.install.as_ref().unwrap();
        assert_eq!(install.strategy, InstallStrategy::BrewFallback, "{folder}");
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        for target in [PlatformTarget::DarwinArm64, PlatformTarget::LinuxX86_64] {
            let InstallPlan::Command { argv, expected_version, version_check, install_dir, bin_dir, .. } = build_manifest_install_plan(&manifest, target, Path::new(INSTALL_ROOT), true).unwrap() else { panic!("{folder}: a command") };
            assert_eq!(argv, vec!["brew".to_owned(), "install".into(), "--formula".into(), formula.into()], "{folder}");
            assert_eq!(expected_version, pin, "{folder}");
            assert_eq!(version_check, VersionCheck::Program, "{folder}: the node reads Homebrew's list for a brew install");
            assert_eq!((install_dir, bin_dir), (None, None), "{folder}");
        }
    }
}

/// WP-CLI is a PHP archive run through `#!/usr/bin/env php`: its manifest
/// still says PHP is needed, and the node now says so too when it is not
/// there rather than `env: php: No such file or directory`.
#[test]
fn wp_cli_says_it_needs_php() {
    let manifest = shipped("wp-cli");
    assert_eq!(manifest.runtime.command(), "wp");
    assert!(manifest.setup_note.as_deref().is_some_and(|note| note.contains("PHP")), "{:?}", manifest.setup_note);
}

/// A CLI that installs with cargo is pinned exactly: the node runs it on
/// `stable` where rustup has no default toolchain. No built-in ships this
/// way today (PostHog's did, before its hosted server), so WP-CLI's
/// manifest is given a cargo install here.
#[test]
fn a_cargo_install_is_pinned_and_names_no_toolchain() {
    let mut raw: serde_json::Value = serde_json::from_str(&shipped_text("wp-cli")).unwrap();
    raw["install"] = serde_json::json!({ "strategy": "cargo", "version": "0.20.2", "package_spec": "example-cli", "no_auto_update": true });
    let manifest = IntegrationManifest::from_value(raw).unwrap();
    let InstallPlan::Command { argv, expected_version, .. } = build_manifest_install_plan(&manifest, PlatformTarget::DarwinArm64, Path::new(INSTALL_ROOT), true).unwrap() else { panic!("a command") };
    assert_eq!(argv.first().map(String::as_str), Some("cargo"));
    assert_eq!(argv.get(1).map(String::as_str), Some("install"), "no toolchain named by the hub: the node adds +stable only when rustup has no default");
    assert_eq!(argv.last().map(String::as_str), Some("example-cli"));
    assert_eq!(expected_version, "0.20.2");
}

/// Which rule the node holds each Homebrew built-in to: a homebrew-core
/// formula (a bare `name`) to its pin as the oldest release taken, a
/// third-party tap's (`owner/tap/name`, Replicate's) to its pin exactly,
/// as its audit's trust boundary says. Every Homebrew built-in is one or
/// the other, and only Replicate comes from a tap.
#[test]
fn only_replicate_is_a_tap_formula_held_to_its_pin_exactly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut taps = Vec::new();
    let mut core = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        let folder = entry.file_name().to_string_lossy().into_owned();
        let Ok(text) = std::fs::read_to_string(entry.path().join("pill-plugin.json")) else { continue };
        let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"));
        let Some(install) = manifest.install.as_ref().filter(|install| install.strategy == InstallStrategy::BrewFallback) else { continue };
        let formula = install.package_spec.as_deref().unwrap();
        if formula.contains('/') { taps.push(folder) } else { core.push(folder) }
    }
    taps.sort();
    core.sort();
    assert_eq!(taps, ["replicate"], "a tap's formula is held to its pin exactly");
    assert_eq!(core, ["diff-pdf", "ffmpeg", "mediainfo", "qpdf", "samtools", "tesseract-ocr", "whisper-cpp"], "homebrew-core: the pin is the oldest release taken");
    let replicate = std::fs::read_to_string(root.join("replicate/AUDIT.md")).unwrap();
    assert!(replicate.contains("If the tap ever moves to another version, the version check refuses the result"), "its trust boundary still holds");
}
