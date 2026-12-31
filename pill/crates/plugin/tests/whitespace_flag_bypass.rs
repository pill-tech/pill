//! Whitespace around a caller's word hides no blocked flag or subcommand
//! (`itm_01MAVTAZKJKEMRQV902E3BJ1BQ`).
//!
//! `urfave/cli` v3 (OSV-Scanner, Forgejo's `tea`, OpenTofu) trims each word
//! (Go's `strings.TrimSpace`) before it decides whether it is a flag, so
//! `" --serve"` is `--serve` to it. The built-ins are read as shipped, and
//! every flag and subcommand they block is held with ASCII and Unicode
//! whitespace around it, at every level; the text ordinary calls carry
//! (list items, front matter) still runs. The shared rule's own edge cases
//! are `pill_proto::integrations_exec`'s unit tests.

use std::path::{Path, PathBuf};

use pill_plugin::integration::{BlockedFlag, CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_arg_prefixes, check_blocked_dotted_flags, check_blocked_flag_spellings, check_blocked_flag_value_suffixes, check_blocked_flags, check_blocked_flags_for_tier, check_blocked_subcommands};

const PADS: [&str; 7] = [" ", "\t", "\n", "\r", "\u{a0}", "\u{2003}", "\u{3000}"];

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "bruno" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/bruno/pill-plugin.json"),
        "forgejo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/forgejo/pill-plugin.json"),
        "opentofu" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/opentofu/pill-plugin.json"),
        "osv-scanner" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/osv-scanner/pill-plugin.json"),
        "pandoc" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pandoc/pill-plugin.json"),
        "seqkit" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/seqkit/pill-plugin.json"),
        "vdirsyncer" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/vdirsyncer/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn read(path: &Path) -> IntegrationManifest {
    let text = std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn load(folder: &str) -> IntegrationManifest {
    read(&manifest_of(folder))
}

fn v(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// `word` with whitespace before it, after it and on both sides.
fn padded(word: &str) -> Vec<String> {
    PADS.iter().flat_map(|pad| [format!("{pad}{word}"), format!("{word}{pad}"), format!("{pad}{word}{pad}")]).collect()
}

/// Every built-in with a `pill-plugin.json`, by its folder.
fn built_ins() -> Vec<(String, IntegrationManifest)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut folders: Vec<String> = std::fs::read_dir(&root)
        .expect("the built-ins' folder")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.join("pill-plugin.json").is_file())
        .map(|path| path.file_name().expect("named").to_string_lossy().into_owned())
        .collect();
    folders.sort();
    folders.into_iter().map(|folder| (folder.clone(), read(&root.join(folder).join("pill-plugin.json")))).collect()
}

#[test]
fn every_built_ins_blocked_flags_hold_with_whitespace_around_them() {
    let mut held = 0;
    for (folder, manifest) in built_ins() {
        for rule in &manifest.runtime.blocked_flags {
            let tier = rule.tier.unwrap_or(CapabilityTier::ReadOnly);
            let sub = rule.subcommand.clone().unwrap_or_default();
            for flag in [rule.flag.clone(), format!("{}=x", rule.flag)] {
                for spelt in padded(&flag) {
                    for ahead in [None, Some("--"), Some(" -- ")] {
                        let argv: Vec<String> = sub.iter().cloned().chain(ahead.map(str::to_owned)).chain([spelt.clone()]).collect();
                        assert!(check_blocked_flags_for_tier(&manifest, tier, &argv).is_err(), "{folder}: {argv:?} runs");
                    }
                }
            }
            held += 1;
        }
    }
    assert!(held > 100, "the built-ins were read: {held}");
}

#[test]
fn every_built_ins_blocked_subcommands_hold_with_whitespace_around_any_word() {
    let mut held = 0;
    for (folder, manifest) in built_ins() {
        for blocked in &manifest.runtime.blocked_subcommands {
            // `runtime.args` that say another subcommand (Nextcloud's `run`)
            // leave the caller's words its arguments: `run worker` is no
            // `worker`, padded or not.
            if manifest.runtime.args.first().is_some_and(|word| !word.starts_with('-') && *word != blocked[0]) {
                assert!(check_blocked_subcommands(&manifest, blocked).is_ok(), "{folder}: {blocked:?} is refused bare");
                continue;
            }
            // What the caller says of it: `runtime.args` may say its first
            // words already (Figma's `connect`).
            let said = blocked.iter().take_while(|word| manifest.runtime.args.contains(word)).count();
            let blocked = &blocked[said..];
            assert!(check_blocked_subcommands(&manifest, blocked).is_err(), "{folder}: {blocked:?} runs bare");
            for at in 0..blocked.len() {
                for spelt in padded(&blocked[at]) {
                    let mut argv = blocked.to_vec();
                    argv[at] = spelt;
                    assert!(check_blocked_subcommands(&manifest, &argv).is_err(), "{folder}: {argv:?} runs");
                }
            }
            held += 1;
        }
    }
    assert!(held > 100, "the built-ins were read: {held}");
}

#[test]
fn osv_scanner_serves_no_report_and_read_only_runs_no_build_or_plugin() {
    let osv = load("osv-scanner");
    for word in ["--serve", "-serve", "--serve=true", "--port=9000", "-port"] {
        for spelt in padded(word) {
            assert!(check_blocked_flags(&osv, &v(&["scan", "source", &spelt, "."])).is_err(), "{spelt:?}");
        }
    }
    for word in ["--call-analysis=rust", "-call-analysis=rust", "--x-plugins=weakcreds", "--experimental-plugins=untested"] {
        for spelt in padded(word) {
            let argv = v(&["scan", "source", &spelt, "."]);
            assert!(check_blocked_flags_for_tier(&osv, CapabilityTier::ReadOnly, &argv).is_err(), "{spelt:?}");
            assert!(check_blocked_flags_for_tier(&osv, CapabilityTier::Standard, &argv).is_ok(), "standard may pass {spelt:?}");
        }
    }
    for call in [[" experimental-mcp", "--sse"], ["\u{a0}update", "x"], [" ", "update"]] {
        assert!(check_blocked_subcommands(&osv, &v(&call)).is_err(), "{call:?}");
    }
    assert!(osv.runtime.tier_allows(CapabilityTier::ReadOnly, &v(&["scan", "source", "."])));
    for first in [" scan", "scan ", "\tfix", " --verbosity=info", " -- "] {
        assert!(!osv.runtime.tier_allows(CapabilityTier::ReadOnly, &v(&[first, "scan"])), "{first:?}");
    }
}

#[test]
fn tea_never_names_another_login() {
    let tea = load("forgejo");
    for word in ["--login", "-login", "-l", "--l", "--login=other", "-l=other", "--agit", "-agit"] {
        for spelt in padded(word) {
            for argv in [v(&["issues", "list", &spelt, "other"]), v(&[&spelt, "other", "issues", "list"]), v(&["issues", "list", " -- ", &spelt])] {
                assert!(check_blocked_flags(&tea, &argv).is_err(), "{argv:?}");
            }
        }
    }
    for call in [&[" login", "add"][..], &["pr", "\tcheckout", "3"], &[" pr", "co", "3"], &["\u{3000}logout"]] {
        assert!(check_blocked_subcommands(&tea, &v(call)).is_err(), "{call:?}");
    }
    assert!(!tea.runtime.tier_allows(CapabilityTier::ReadOnly, &v(&["issues", " list"])));
    // What an issue says is no flag, however its text starts or ends.
    for text in ["\n- the login page fails\n- so does logout\n", " - list item", "\n---\nlogin: x\n---\n", " -- a note", "Login fails \n", " the --login flag"] {
        let argv = v(&["issues", "create", "--title", "Login", "--description", text]);
        assert!(check_blocked_flags_for_tier(&tea, CapabilityTier::ReadOnly, &argv).is_ok(), "{text:?}");
        assert!(check_blocked_subcommands(&tea, &argv).is_ok(), "{text:?}");
    }
}

#[test]
fn opentofu_neither_signs_in_nor_edits_a_shell_profile() {
    let mut tofu = load("opentofu");
    for call in [&[" login"][..], &["login\n", "app.example.com"], &["-chdir=infra", "\u{a0}login"], &["\t-chdir=infra", "login"]] {
        assert!(check_blocked_subcommands(&tofu, &v(call)).is_err(), "{call:?}");
    }
    // The spellings that reached `tofu` 1.13.11 as the flag, held whether or
    // not the manifest names the flag yet.
    for flag in ["-install-autocomplete", "--install-autocomplete"] {
        if !tofu.runtime.blocked_flags.iter().any(|rule| rule.flag == flag) {
            tofu.runtime.blocked_flags.push(BlockedFlag { subcommand: None, flag: flag.into(), tier: None });
        }
    }
    for word in [" -install-autocomplete", "\t--install-autocomplete", "-install-autocomplete ", "\u{a0}-install-autocomplete", " --install-autocomplete=true"] {
        assert!(check_blocked_flags(&tofu, &v(&[word])).is_err(), "{word:?}");
        assert!(check_blocked_flags(&tofu, &v(&[" -- ", word])).is_err(), "{word:?}");
    }
    for call in [&["plan", "-out=plan.bin"][..], &["plan", "-var", "motd=\n- login\n"], &["state", "show", "aws_instance.login"]] {
        assert!(check_blocked_flags(&tofu, &v(call)).is_ok() && check_blocked_subcommands(&tofu, &v(call)).is_ok(), "{call:?}");
    }
}

/// The other rules on a caller's words, each on a built-in that sets it.
#[test]
fn the_other_word_rules_read_past_whitespace_too() {
    let (seqkit, pandoc, bruno, vdirsyncer) = (load("seqkit"), load("pandoc"), load("bruno"), load("vdirsyncer"));
    for pad in PADS {
        assert!(check_blocked_arg_prefixes(&seqkit, &v(&["grep", &format!("{pad}-f|touch x")])).is_err(), "{pad:?}");
        assert!(check_blocked_flag_value_suffixes(&pandoc, &v(&["a.md", &format!("{pad}-t"), "./wlua"])).is_err(), "{pad:?}");
        assert!(check_blocked_flag_value_suffixes(&pandoc, &v(&["a.md", &format!("--to{pad}"), "./wlua"])).is_err(), "{pad:?}");
        assert!(check_blocked_dotted_flags(&bruno, &v(&["run", &format!("{pad}--sandbox.x=1")])).is_err(), "{pad:?}");
    }
    // vdirsyncer folds its flags' names (`runtime.normalize_blocked_flags`).
    for word in ["--CONFIG", "--_config=x", "--c", "--Verbosity"] {
        for spelt in padded(word) {
            assert!(check_blocked_flag_spellings(&vdirsyncer, std::slice::from_ref(&spelt)).is_err(), "{spelt:?}");
        }
    }
}
