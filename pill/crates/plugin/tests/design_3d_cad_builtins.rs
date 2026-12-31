//! The design, creative and 3D/CAD built-ins (KiCad, glTF Checker,
//! CadQuery, PDF Print Check, Figma), read as shipped: each passes the
//! validator, and the guards its AUDIT.md promises hold in the runner.
//!
//! Run with `cargo test -p pill-plugin --test design_3d_cad_builtins`.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_dotted_flags, check_blocked_flags, check_blocked_flags_for_tier, check_blocked_subcommands};

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "cadquery" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/cadquery/pill-plugin.json"),
        "figma" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/figma/pill-plugin.json"),
        "gltf-tools" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gltf-tools/pill-plugin.json"),
        "kicad" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/kicad/pill-plugin.json"),
        "pdfcpu" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pdfcpu/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn load(folder: &str) -> IntegrationManifest {
    let path = manifest_of(folder);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{folder}: {err}"));
    IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// Whether a caller at `tier` may run `words`: not a blocked subcommand,
/// no blocked flag at that level, no dotted flag where those are refused,
/// and on the level's allowlist.
fn runs(m: &IntegrationManifest, tier: CapabilityTier, words: &[&str]) -> bool {
    let call = argv(words);
    check_blocked_subcommands(m, &call).is_ok() && check_blocked_flags_for_tier(m, tier, &call).is_ok() && check_blocked_dotted_flags(m, &call).is_ok() && m.runtime.tier_allows(tier, &call)
}

const FOLDERS: [&str; 5] = ["kicad", "gltf-tools", "cadquery", "pdfcpu", "figma"];

#[test]
fn each_ships_valid_with_an_icon_and_an_audit() {
    for folder in FOLDERS {
        let path = manifest_of(folder);
        let dir = path.parent().unwrap();
        let m = load(folder);
        assert_eq!(m.check(Some(dir), true), Ok(()), "{folder}");
        assert_eq!(m.id, format!("dev.pill.{folder}"), "{folder}: id and folder agree");
        assert!(dir.join("icon.svg").is_file() && dir.join("AUDIT.md").is_file(), "{folder}: icon and audit");
        assert!(m.install.as_ref().is_some_and(|i| i.no_auto_update), "{folder}: never updates itself");
        assert!(m.permissions.public_webhook.is_none() && m.triggers.is_empty(), "{folder}: no webhook, no triggers");
    }
}

#[test]
fn kicad_never_saves_the_board_runs_a_jobset_or_reports_crashes() {
    let m = load("kicad");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for call in [
            &["pcb", "drc", "--save-board", "board.kicad_pcb"][..],
            &["pcb", "drc", "--refill-zones", "--save-board", "board.kicad_pcb"],
            &["pcb", "drc", "--save-board=true", "board.kicad_pcb"],
            &["pcb", "drc", "--SAVE-BOARD", "board.kicad_pcb"],
            &["pcb", "drc", "board.kicad_pcb", "--", "--save-board"],
            &["jobset", "run", "fab.kicad_jobset"],
            &["JOBSET", "run", "fab.kicad_jobset"],
            &["jobset", "run", "--stop-on-error", "fab.kicad_jobset"],
        ] {
            assert!(!runs(&m, tier, call), "kicad {tier:?} refuses {call:?}");
        }
    }
    assert!(check_blocked_flags(&m, &argv(&["pcb", "drc", "--save-board", "b.kicad_pcb"])).is_err());
    // Everyday checks and exports run on a Read-only grant.
    for call in [
        &["version"][..],
        &["pcb", "drc", "--format", "json", "--severity-all", "-o", "drc.json", "board.kicad_pcb"],
        &["pcb", "drc", "--refill-zones", "--format", "json", "-o", "drc.json", "board.kicad_pcb"],
        &["sch", "erc", "--format", "json", "-o", "erc.json", "board.kicad_sch"],
        &["sch", "export", "bom", "-o", "bom.csv", "board.kicad_sch"],
        &["pcb", "export", "gerbers", "-o", "gerbers/", "board.kicad_pcb"],
        &["pcb", "export", "step", "-o", "board.step", "board.kicad_pcb"],
        &["pcb", "render", "-o", "top.png", "board.kicad_pcb"],
    ] {
        assert!(runs(&m, CapabilityTier::ReadOnly, call), "kicad read-only runs {call:?}");
    }
    assert!(!m.setup_note.as_deref().unwrap_or_default().contains("never saved"), "the setup note matches what Standard may do");
    // Rewriting a design file in place is Standard's.
    assert!(!runs(&m, CapabilityTier::ReadOnly, &["pcb", "upgrade", "board.kicad_pcb"]));
    assert!(runs(&m, CapabilityTier::Standard, &["pcb", "upgrade", "board.kicad_pcb"]));
}

#[test]
fn gltf_checker_never_loads_a_config_module_and_reads_on_read_only() {
    let m = load("gltf-tools");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for call in [&["--config", "./x.mjs", "inspect", "a.glb"][..], &["inspect", "a.glb", "--config=./x.mjs"], &["optimize", "a.glb", "b.glb", "--CONFIG", "x.mjs"]] {
            assert!(!runs(&m, tier, call), "gltf-tools {tier:?} refuses {call:?}");
        }
    }
    // Network reads (`--allow-net`, camelCased by the CLI's parser) stay off at every level.
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for call in [
            &["inspect", "a.glb", "--allow-net"][..],
            &["inspect", "a.glb", "--allowNet=true"],
            &["inspect", "a.glb", "--allow_net"],
            &["inspect", "a.glb", "--allow.net"],
            &["inspect", "https://example.com/m.glb", "--ALLOW-NET"],
            &["optimize", "a.gltf", "b.glb", "--allownet"],
        ] {
            assert!(!runs(&m, tier, call), "gltf-tools {tier:?} refuses {call:?}");
        }
    }
    assert!(m.runtime.block_dotted_flags(), "gltf-tools refuses dotted option names");
    assert!(runs(&m, CapabilityTier::ReadOnly, &["inspect", "a.glb", "--format", "md"]));
    assert!(runs(&m, CapabilityTier::ReadOnly, &["validate", "a.glb"]));
    assert!(!runs(&m, CapabilityTier::ReadOnly, &["optimize", "a.glb", "b.glb"]));
    assert!(runs(&m, CapabilityTier::Standard, &["optimize", "a.glb", "b.glb", "--compress", "meshopt"]));
}

#[test]
fn pdf_print_check_stays_offline_in_its_own_folder() {
    let m = load("pdfcpu");
    assert_eq!(m.runtime.args, argv(&["--offline"]));
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for call in [&["--offline=false", "validate", "a.pdf"][..], &["-o=false", "validate", "a.pdf"], &["--conf", "/tmp/x", "validate", "a.pdf"], &["-c", "disable", "info", "a.pdf"], &["validate", "-c", "/tmp/x", "a.pdf"]] {
            assert!(!runs(&m, tier, call), "pdfcpu {tier:?} refuses {call:?}");
        }
    }
    for call in [&["validate", "--mode", "strict", "a.pdf"][..], &["info", "--fonts", "--json", "a.pdf"], &["boxes", "list", "a.pdf"], &["images", "list", "a.pdf"], &["signatures", "validate", "a.pdf"]] {
        assert!(runs(&m, CapabilityTier::ReadOnly, call), "pdfcpu read-only runs {call:?}");
    }
    for call in [&["optimize", "a.pdf"][..], &["boxes", "add", "bleed:[0 0 612 792]", "a.pdf", "b.pdf"], &["validate", "--force", "a.pdf"]] {
        assert!(!runs(&m, CapabilityTier::ReadOnly, call), "pdfcpu read-only refuses {call:?}");
    }
    assert!(runs(&m, CapabilityTier::Standard, &["--force", "optimize", "a.pdf", "b.pdf"]));
}

#[test]
fn cadquery_runs_scripts_so_it_is_standard_alone() {
    let m = load("cadquery");
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::Standard]);
    let install = m.install.as_ref().expect("cadquery installs");
    assert!(install.allow_scripts && install.git_rev.as_deref().is_some_and(|rev| rev.len() == 40));
    assert!(install.constraints.iter().any(|c| c == "cadquery==2.8.0"));
}

#[test]
fn figma_is_one_read_only_stdio_server_with_no_dotenv_or_telemetry() {
    let m = load("figma");
    assert_eq!(m.runtime.capability_tiers, vec![CapabilityTier::ReadOnly]);
    for pinned in ["--stdio", "--no-telemetry", "--skip-image-downloads", "--env=/dev/null"] {
        assert!(m.runtime.args.iter().any(|a| a == pinned), "figma pins {pinned}");
    }
    assert_eq!(m.runtime.env_overrides.get("FRAMELINK_TELEMETRY").map(String::as_str), Some("off"));
    assert_eq!(m.permissions.network, vec!["api.figma.com".to_string()]);
}
