//! The Legal & Compliance core built-ins as shipped: Word Redlining
//! (`dev.pill.adeu`), GovInfo (`dev.pill.govinfo`) and the Legal Citation
//! Extractor (`dev.pill.citeurl`).
//!
//! Adeu at Read-only access reads and prints, and writes nothing: only
//! `extract`, `diff` and `help` run, and every spelling of its output flag
//! (`-o`, `--output` and the unique `argparse` prefixes) is refused there,
//! while Standard access keeps them. Its document cache is off and, if a
//! later version ignored that, kept inside the profile. GovInfo reaches only
//! GPO's server, through the egress proxy, with its key from the
//! environment, at Read-only access alone. CiteURL is offline: at Read-only
//! access it only lists, links and looks up citations, printing them, and at
//! no level does it serve a web app or open a browser.
use std::path::{Path, PathBuf};

use pill_plugin::installer::{build_manifest_install_plan, InstallPlan, PlatformTarget, VersionCheck};
use pill_plugin::integration::{CapabilityTier, IntegrationManifest};
use pill_plugin::runner::{check_blocked_flags_for_tier, check_blocked_subcommands, RunnerError};
use serde_json::Value;

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "adeu" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/adeu/pill-plugin.json"),
        "citeurl" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/citeurl/pill-plugin.json"),
        "govinfo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/govinfo/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn load(folder: &str) -> (IntegrationManifest, Value) {
    let path = manifest_of(folder);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"));
    assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
    (manifest, serde_json::from_str(&text).unwrap())
}

/// Whether a caller at `tier` may run `argv`: its level's subcommands, no
/// blocked subcommand, no flag blocked at that level.
fn runs(manifest: &IntegrationManifest, tier: CapabilityTier, argv: &[&str]) -> bool {
    let argv = strings(argv);
    manifest.runtime.tier_allows(tier, &argv) && check_blocked_subcommands(manifest, &argv).is_ok() && check_blocked_flags_for_tier(manifest, tier, &argv).is_ok()
}

#[test]
fn adeu_read_only_reads_and_prints_but_never_writes() {
    let (adeu, _) = load("adeu");
    let ro = CapabilityTier::ReadOnly;
    for argv in [
        &["extract", "contract.docx"][..],
        &["extract", "contract.docx", "--page", "all", "--json"],
        &["extract", "contract.docx", "--mode", "changes"],
        &["diff", "v1.docx", "v2.docx"],
        &["diff", "v1.docx", "v2.docx", "--json"],
        &["help"],
        &["help", "apply"],
    ] {
        assert!(runs(&adeu, ro, argv), "read-only runs {argv:?}");
    }
    // Every spelling of the output flag, on both subcommands, is refused.
    for argv in [
        &["extract", "contract.docx", "-o", "out.md"][..],
        &["extract", "contract.docx", "-oout.md"],
        &["extract", "contract.docx", "--output", "out.md"],
        &["extract", "contract.docx", "--output=out.md"],
        &["extract", "contract.docx", "--OUTPUT", "out.md"],
        &["extract", "contract.docx", "--out", "out.md"],
        &["extract", "contract.docx", "--outp=out.md"],
        &["extract", "contract.docx", "--outpu", "out.md"],
        &["diff", "v1.docx", "v2.docx", "-o", "/Users/member/Clients/Acme/MSA-signed.docx"],
        &["diff", "v1.docx", "v2.docx", "--o", "x.docx"],
        &["diff", "v1.docx", "v2.docx", "--ou", "x.docx"],
        &["-o", "x.md", "extract", "contract.docx"],
    ] {
        let words = strings(argv);
        assert!(matches!(check_blocked_flags_for_tier(&adeu, ro, &words), Err(RunnerError::BlockedFlag { .. })), "read-only refuses {argv:?}");
        assert!(!runs(&adeu, ro, argv), "read-only refuses {argv:?}");
    }
    // Writers are not read-only subcommands at all.
    for argv in [
        &["markup", "contract.docx", "edits.json"][..],
        &["apply", "contract.docx", "edits.json", "-o", "out.docx"],
        &["accept-all", "contract.docx", "-o", "out.docx"],
        &["sanitize", "contract.docx", "-o", "out.docx"],
    ] {
        assert!(!adeu.runtime.tier_allows(ro, &strings(argv)), "read-only never runs {argv:?}");
    }
}

#[test]
fn adeu_standard_keeps_its_writers_and_output_flag() {
    let (adeu, _) = load("adeu");
    let std_ = CapabilityTier::Standard;
    for argv in [
        &["extract", "contract.docx", "-o", "out.md"][..],
        &["extract", "contract.docx", "--output=out.md"],
        &["diff", "v1.docx", "v2.docx", "-o", "redline.docx"],
        &["markup", "contract.docx", "edits.json"],
        &["markup", "contract.docx", "edits.json", "-o", "out.md"],
        &["apply", "contract.docx", "edits.json", "-o", "out.docx", "--author", "Jane Doe"],
        &["accept-all", "contract.docx", "-o", "clean.docx"],
        &["sanitize", "contract.docx", "--keep-markup", "-o", "to-send.docx"],
    ] {
        assert!(runs(&adeu, std_, argv), "standard runs {argv:?}");
    }
}

#[test]
fn adeu_never_runs_init_serve_or_live_word_at_any_level() {
    let (adeu, _) = load("adeu");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for argv in [
            &["init"][..],
            &["init", "--scope", "docx"],
            &["serve"],
            &["extract", "--live"],
            &["extract", "--li"],
            &["apply", "--l", "edits.json"],
            &["apply", "--LIVE", "edits.json"],
        ] {
            assert!(!runs(&adeu, tier, argv), "{tier:?} refuses {argv:?}");
        }
    }
}

#[test]
fn adeu_keeps_no_document_cache_outside_its_profile() {
    let (adeu, value) = load("adeu");
    assert_eq!(adeu.runtime.env_overrides.get("ADEU_NO_CACHE").map(String::as_str), Some("1"), "the cache is off");
    assert_eq!(value["profiles"]["extra_dir_envs"]["ADEU_CACHE_DIR"], "cache/adeu", "and kept in the profile if it ever runs");
    assert!(adeu.permissions.network.is_empty(), "offline");
}

#[test]
fn govinfo_reaches_gpo_alone_through_the_egress_proxy_with_its_key_from_the_environment() {
    let (govinfo, value) = load("govinfo");
    let args = &govinfo.runtime.args;
    assert_eq!(args.first().map(String::as_str), Some("https://api.govinfo.gov/mcp"));
    for pinned in ["--no-oauth", "--enable-proxy"] {
        assert!(args.iter().any(|a| a == pinned), "pins {pinned}: {args:?}");
    }
    let at = args.iter().position(|a| a == "--transport").expect("pins --transport");
    assert_eq!(args.get(at + 1).map(String::as_str), Some("http-only"));
    let at = args.iter().position(|a| a == "--header").expect("pins one header");
    assert_eq!(args.get(at + 1).map(String::as_str), Some("X-Api-Key:${GOVINFO_API_KEY}"), "the key by its variable's name, never written out");
    assert_eq!(args.iter().filter(|a| *a == "--header").count(), 1);
    assert_eq!(govinfo.permissions.network, ["api.govinfo.gov"]);
    assert_eq!(govinfo.runtime.capability_tiers, [CapabilityTier::ReadOnly]);
    // The key check keeps the server's refusal visible: never --silent.
    let test_args: Vec<&str> = value["auth"]["test_args"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!test_args.is_empty() && !test_args.contains(&"--silent"), "{test_args:?}");
    // A caller can never add a header, plain HTTP or a sign-in of its own.
    let refused = |argv: &[&str]| check_blocked_flags_for_tier(&govinfo, CapabilityTier::ReadOnly, &strings(argv)).is_err();
    for argv in [&["--header", "X-Other:1"][..], &["--header-command", "sh"], &["--allow-http"], &["--transport", "sse-only"], &["--negotiate"], &["--negotiate-spn", "HTTP/x"], &["--debug"]] {
        assert!(refused(argv), "{argv:?}");
    }
}

#[test]
fn safe_docx_is_held_back() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/safe-docx");
    assert!(!folder.exists(), "Word Comparison waits for a working-folder root binding");
}

#[test]
fn citeurl_read_only_lists_and_links_citations_but_never_writes() {
    let (citeurl, _) = load("citeurl");
    let ro = CapabilityTier::ReadOnly;
    for argv in [
        &["process", "-a", "-i", "brief.txt"][..],
        &["process", "-a", "5", "-i", "brief.txt"],
        &["process", "-m", "-i", "brief.md"],
        &["process", "-i", "brief.html", "-r", "-c", "cite"],
        &["process", "-a", "-t", "extra-sources.yaml", "-i", "memo.txt"],
        &["process", "--authorities", "--input=brief.txt"],
        &["process", "-ma", "-i", "brief.md"],
        &["p", "-a", "-i", "brief.txt"],
        &["process", "See 347 U.S. 483."],
        &["lookup", "42 U.S.C. § 1983"],
        &["lookup", "-s", "29 C.F.R. § 1630.2"],
        &["lookup", "-n", "-t", "extra-sources.yaml", "Ex. Code § 12"],
        &["l", "347 U.S. 483"],
        &["process", "-h"],
        &["lookup", "--help"],
    ] {
        assert!(runs(&citeurl, ro, argv), "read-only runs {argv:?}");
    }
    // Every spelling of the output flag is refused: `-o` alone, in a short
    // cluster, glued to its value, and each unique `argparse` prefix of
    // `--output`, in any case.
    for argv in [
        &["process", "-i", "brief.txt", "-o", "linked.html"][..],
        &["process", "-i", "brief.txt", "-olinked.html"],
        &["process", "-mo", "linked.md", "-i", "brief.md"],
        &["process", "-rmo", "linked.md", "-i", "brief.md"],
        &["process", "-i", "brief.txt", "--output", "linked.html"],
        &["process", "-i", "brief.txt", "--output=linked.html"],
        &["process", "-i", "brief.txt", "--OUTPUT", "linked.html"],
        &["process", "-i", "brief.txt", "--o", "x.html"],
        &["process", "-i", "brief.txt", "--ou", "x.html"],
        &["process", "-i", "brief.txt", "--out", "x.html"],
        &["process", "-i", "brief.txt", "--outp=x.html"],
        &["process", "-i", "brief.txt", "--outpu", "/Users/member/Clients/Acme/brief.html"],
        &["p", "-i", "brief.txt", "-o", "x.html"],
        &["-o", "x.html", "process", "-i", "brief.txt"],
    ] {
        let words = strings(argv);
        assert!(matches!(check_blocked_flags_for_tier(&citeurl, ro, &words), Err(RunnerError::BlockedFlag { .. })), "read-only refuses {argv:?}");
        assert!(!runs(&citeurl, ro, argv), "read-only refuses {argv:?}");
    }
    // `makejs` writes a page or script of its own: Standard only. A flag
    // before the subcommand leaves it unknown, so it never runs either.
    for argv in [&["makejs"][..], &["m"], &["makejs", "-e"], &["makejs", "-s", "-o", "page.html"], &["--help"], &["-h"], &[]] {
        assert!(!citeurl.runtime.tier_allows(ro, &strings(argv)), "read-only never runs {argv:?}");
    }
}

#[test]
fn citeurl_standard_keeps_its_output_flag_and_makejs() {
    let (citeurl, _) = load("citeurl");
    let std_ = CapabilityTier::Standard;
    for argv in [
        &["process", "-i", "brief.html", "-o", "brief-linked.html"][..],
        &["process", "-mo", "brief-linked.md", "-i", "brief.md"],
        &["process", "-i", "brief.txt", "--output=brief-linked.html"],
        &["process", "-a", "-i", "brief.txt"],
        &["lookup", "347 U.S. 483"],
        &["makejs", "-e", "-o", "citeurl.html"],
        &["m", "-s"],
        &["--help"],
    ] {
        assert!(runs(&citeurl, std_, argv), "standard runs {argv:?}");
    }
}

#[test]
fn citeurl_never_serves_a_web_app_or_opens_a_browser_at_any_level() {
    let (citeurl, _) = load("citeurl");
    for tier in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
        for argv in [
            &["host"][..],
            &["h"],
            &["host", "-s", "-p", "8080"],
            &["h", "--serve"],
            &["HOST"],
            &["lookup", "-b", "347 U.S. 483"],
            &["lookup", "--browse", "347 U.S. 483"],
            &["lookup", "-sb", "347 U.S. 483"],
            &["lookup", "--BROWSE", "347 U.S. 483"],
            &["process", "-b", "-i", "brief.txt"],
            &["process", "-mb", "-i", "brief.md"],
            &["process", "--b", "-i", "brief.txt"],
            &["process", "--br", "-i", "brief.txt"],
            &["process", "--bro", "-i", "brief.txt"],
            &["lookup", "--brow", "347 U.S. 483"],
            &["lookup", "--brows", "347 U.S. 483"],
            &["l", "--browse=1", "347 U.S. 483"],
        ] {
            assert!(!runs(&citeurl, tier, argv), "{tier:?} refuses {argv:?}");
        }
        for argv in [&["host"][..], &["h", "-p", "53037"]] {
            assert!(matches!(check_blocked_subcommands(&citeurl, &strings(argv)), Err(RunnerError::Blocked { .. })), "{tier:?} refuses {argv:?}");
        }
        assert!(matches!(check_blocked_flags_for_tier(&citeurl, tier, &strings(&["lookup", "--bro", "x"])), Err(RunnerError::BlockedFlag { .. })));
    }
}

/// Review 1 P2-1, closed by `itm_01MAC4HQ3Y1Z4RXS34BRRC0BND`: CPython
/// before 3.11.9 and 3.12.0-3.12.2 `argparse` reads the tail after `=` in a
/// single-dash word of a flag that takes no value as more flags (`-m=b` is
/// `-m -b`). CiteURL sets `runtime.argparse_clusters`, so the runner reads
/// a one-letter blocked flag there too: these reach neither `-b` at any
/// level nor `-o` at Read-only, on any Python.
#[test]
fn citeurl_refuses_flags_older_argparse_reads_after_an_equals_sign() {
    let (citeurl, value) = load("citeurl");
    assert_eq!(value["runtime"]["argparse_clusters"], true);
    for (tier, argv, flag) in [
        (CapabilityTier::ReadOnly, &["process", "-m=b", "-i", "brief.md"][..], "-b"),
        (CapabilityTier::Standard, &["process", "-m=b", "-i", "brief.md"], "-b"),
        (CapabilityTier::ReadOnly, &["lookup", "-s=b", "347 U.S. 483"], "-b"),
        (CapabilityTier::Standard, &["lookup", "-s=b", "347 U.S. 483"], "-b"),
        (CapabilityTier::Standard, &["p", "-rn=sb", "-i", "brief.md"], "-b"),
        (CapabilityTier::ReadOnly, &["process", "-m=ox", "-i", "brief.md"], "-o"),
        (CapabilityTier::ReadOnly, &["l", "-n=o", "out.txt", "347 U.S. 483"], "-o"),
    ] {
        assert!(
            matches!(check_blocked_flags_for_tier(&citeurl, tier, &strings(argv)), Err(RunnerError::BlockedFlag { flag: ref got, .. }) if got == flag),
            "{tier:?} {argv:?}: refused as {flag}"
        );
    }
    // Writing a file stays Standard's.
    assert!(check_blocked_flags_for_tier(&citeurl, CapabilityTier::Standard, &strings(&["process", "-m=ox", "-i", "brief.md"])).is_ok());
    // The same letters before `=` stay refused, and plain flags run.
    for argv in [&["process", "-mb=x", "-i", "brief.md"][..], &["process", "-mo=x", "-i", "brief.md"], &["lookup", "-b=1", "347 U.S. 483"]] {
        assert!(check_blocked_flags_for_tier(&citeurl, CapabilityTier::ReadOnly, &strings(argv)).is_err(), "{argv:?}");
    }
    for argv in [&["process", "-m", "-r", "-i", "brief.md"][..], &["lookup", "-s", "-n", "347 U.S. 483"], &["process", "-m=x", "-i", "brief.md"]] {
        assert!(check_blocked_flags_for_tier(&citeurl, CapabilityTier::ReadOnly, &strings(argv)).is_ok(), "{argv:?}");
    }
}

#[test]
fn citeurl_is_offline_with_nothing_to_sign_in_to() {
    let (citeurl, value) = load("citeurl");
    assert!(citeurl.permissions.network.is_empty(), "offline");
    assert_eq!(value["auth"]["flow"], "none");
    assert_eq!(value["install"]["strategy"], "uv");
    assert_eq!(value["install"]["version"], "12.0.4");
    assert_eq!(value["install"]["no_auto_update"], true);
    assert_eq!(citeurl.runtime.capability_tiers, [CapabilityTier::ReadOnly, CapabilityTier::Standard]);
    assert!(citeurl.runtime.args.is_empty(), "no pinned words: {:?}", citeurl.runtime.args);
}

/// CiteURL 12.0.4 imports `markdown` but does not declare it, so Pill
/// installs `markdown==3.11.4` beside it (`install.with`), wheels only, in a
/// folder keyed by that pin; uv's list is still held to CiteURL's version.
#[test]
fn citeurl_installs_with_its_undeclared_markdown_dependency_pinned() {
    let (citeurl, value) = load("citeurl");
    assert_eq!(value["install"]["with"], serde_json::json!(["markdown==3.11.4"]));
    for target in [PlatformTarget::LinuxX86_64, PlatformTarget::DarwinArm64] {
        let plan = build_manifest_install_plan(&citeurl, target, Path::new("/opt/pill/installs"), true).unwrap();
        let InstallPlan::Command { argv, expected_version, version_check, install_dir, files, .. } = plan else { panic!("a command: {plan:?}") };
        assert_eq!(argv, strings(&["uv", "tool", "install", "--no-cache", "--python", "3.12", "--no-build", "--with", "markdown==3.11.4", "citeurl==12.0.4"]));
        assert_eq!(expected_version, "12.0.4");
        assert_eq!(version_check, VersionCheck::UvToolList { argv: strings(&["uv", "tool", "list"]), package: "citeurl".into() });
        assert_eq!(install_dir, Some(Path::new("/opt/pill/installs/dev.pill.citeurl/12.0.4+w-079c78ed81bd.py312").to_path_buf()));
        assert!(files.is_empty());
    }
    // Only as a package Pill ships.
    assert!(build_manifest_install_plan(&citeurl, PlatformTarget::LinuxX86_64, Path::new("/opt/pill/installs"), false).is_err());
    assert!(citeurl.check(None, false).is_err());
}
