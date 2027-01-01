//! The eleven worldwide legal built-ins (`dev.pill.gleif` ...
//! `dev.pill.uruguay-impo`): one audited first-party program,
//! `pill-tech/pill-legal-cli` `v0.1.0` (MIT), each built-in pinned to one
//! command group by `runtime.args`, its read-only commands by
//! `tier_subcommands`, and exactly the hosts that group's `SECURITY.md` names
//! by `permissions.network`. Each folder's AUDIT.md has the provenance.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pill_plugin::installer::{build_manifest_install_plan, build_package_install_argv, InstallPlan, InstallStrategy, PlatformTarget};
use pill_plugin::integration::{AuthFlow, CapabilityTier, ExecutionLocality, IntegrationCategory, IntegrationManifest, IntegrationTier, OsKind, ProfileIsolationStrategy, RuntimeMode};
use pill_plugin::runner::{check_blocked_flags, check_blocked_subcommands};
use serde_json::Value;

const RELEASE: &str = "https://github.com/pill-tech/pill-legal-cli/releases/download/v0.1.0/";

/// Each platform's archive and its SHA-256, as the release's `SHA256SUMS.txt`
/// and GitHub's asset digests both say.
const ASSETS: [(PlatformTarget, &str, &str); 5] = [
    (PlatformTarget::DarwinArm64, "pill-legal-v0.1.0-darwin-arm64.tar.gz", "d639b969cff4f485f2ca943f6e68e83e025378d10f28bc0aa8408c49559128cc"),
    (PlatformTarget::DarwinX86_64, "pill-legal-v0.1.0-darwin-x86_64.tar.gz", "2144daa60264361d78e9389e54e468570ae9e05a0a8d593ab7ecc816351598bd"),
    (PlatformTarget::LinuxX86_64, "pill-legal-v0.1.0-linux-x86_64.tar.gz", "44a198a31572142dc3e8972793215028677bf03f7809e245466e2d9c64b4d737"),
    (PlatformTarget::LinuxArm64, "pill-legal-v0.1.0-linux-arm64.tar.gz", "dd67895cc4917a90abc11962cf36e13f806129d68e5d4d1ede02e37ba469a423"),
    (PlatformTarget::WindowsX86_64, "pill-legal-v0.1.0-windows-x86_64.zip", "27698e621e30d5bdb595290689c0d1c9425d6b49ea62de52f4a981f75cd70e5e"),
];

/// Folder, command group, Read-only commands, outbound hosts.
struct Legal {
    folder: &'static str,
    group: &'static str,
    reads: &'static [&'static str],
    hosts: &'static [&'static str],
}

const LEGAL: [Legal; 11] = [
    Legal { folder: "gleif", group: "gleif", reads: &["lookup", "search"], hosts: &["api.gleif.org"] },
    Legal { folder: "women-business-law", group: "wbl", reads: &["economies", "score"], hosts: &["wbl.worldbank.org"] },
    Legal { folder: "eur-lex", group: "eur-lex", reads: &["celex", "search"], hosts: &["publications.europa.eu"] },
    Legal {
        folder: "european-law",
        group: "eu-national",
        reads: &["search", "get", "list"],
        hosts: &[
            "data.bka.gv.at",
            "ogd.ris.bka.gv.at",
            "www.gesetze-im-internet.de",
            "www.rechtsprechung-im-internet.de",
            "www.boe.es",
            "data.riksdagen.se",
            "api.lovdata.no",
            "www.retsinformation.dk",
            "opendata.finlex.fi",
            "api.sejm.gov.pl",
            "www.irishstatutebook.ie",
            "api.oireachtas.ie",
        ],
    },
    Legal { folder: "uk-legislation", group: "uk-leg", reads: &["get", "contents"], hosts: &["www.legislation.gov.uk"] },
    Legal { folder: "canada-laws", group: "canada", reads: &["get"], hosts: &["api.github.com", "raw.githubusercontent.com"] },
    Legal { folder: "australia-legislation", group: "australia", reads: &["get", "search"], hosts: &["api.prod.legislation.gov.au"] },
    Legal { folder: "japan-laws", group: "japan", reads: &["get", "search"], hosts: &["laws.e-gov.go.jp"] },
    Legal { folder: "korea-law", group: "korea", reads: &["search", "article"], hosts: &["www.law.go.kr"] },
    Legal { folder: "taiwan-laws", group: "taiwan", reads: &["search", "get"], hosts: &["law.moj.gov.tw"] },
    Legal { folder: "uruguay-impo", group: "uruguay", reads: &["article"], hosts: &["www.impo.com.uy"] },
];

/// Every command group the program has: a built-in may reach its own alone.
const GROUPS: [&str; 11] = ["gleif", "wbl", "eur-lex", "eu-national", "uk-leg", "canada", "australia", "japan", "korea", "taiwan", "uruguay"];

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn package_dir(id: &str) -> PathBuf {
    match id {
        "australia-legislation" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/australia-legislation"),
        "canada-laws" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/canada-laws"),
        "courtlistener" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/courtlistener"),
        "eur-lex" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/eur-lex"),
        "european-law" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/european-law"),
        "gleif" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gleif"),
        "japan-laws" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/japan-laws"),
        "korea-law" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/korea-law"),
        "taiwan-laws" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/taiwan-laws"),
        "uk-legislation" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/uk-legislation"),
        "uruguay-impo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/uruguay-impo"),
        "women-business-law" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/women-business-law"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn load(folder: &str) -> (IntegrationManifest, Value) {
    let text = std::fs::read_to_string(package_dir(folder).join("pill-plugin.json")).unwrap_or_else(|err| panic!("{folder}: {err}"));
    let manifest = IntegrationManifest::from_json(&text).unwrap_or_else(|err| panic!("{folder}: {err}"));
    (manifest, serde_json::from_str(&text).unwrap())
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|word| (*word).to_owned()).collect()
}

/// A quick example's words as a shell would split them: whitespace apart,
/// double quotes holding a phrase together. No escapes or variables: the
/// examples use none.
fn split(example: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in example.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    assert!(!quoted, "{example}: an unclosed quote");
    if any {
        out.push(word);
    }
    out
}

/// A recommend-when note's clauses, split as the hub splits them: at `. `,
/// then at `; ` (`pill_hub::integrations::fits_when`).
fn clauses(note: &str) -> Vec<String> {
    note.split(". ").flat_map(|sentence| sentence.split("; ")).map(str::to_owned).collect()
}

/// A clause that says what an integration is not for: starts "Not" or
/// "Never", told to agents and never matched by the hub.
fn negative(clause: &str) -> bool {
    let lower = clause.trim_start().to_lowercase();
    lower.starts_with("not ") || lower.starts_with("never ")
}

/// What a Read-only call may run: its allowlist, and the runner's own
/// blocked words and flags.
fn reads(manifest: &IntegrationManifest, caller: &[String]) -> bool {
    check_blocked_subcommands(manifest, caller).is_ok() && check_blocked_flags(manifest, caller).is_ok() && manifest.runtime.tier_allows(CapabilityTier::ReadOnly, caller)
}

#[test]
fn every_legal_built_in_passes_the_validator_with_its_icon() {
    // Full colour (ask_01MACQXGXXV0YEPRA3XCT02R2F): `currentColor` or a literal colour, never a reference.
    let paint = regex::Regex::new(r#"\b(fill|stroke)="([^"]*)""#).unwrap();
    let safe = regex::Regex::new(r"^(?:none|currentColor|#[0-9A-Fa-f]{3,4}|#[0-9A-Fa-f]{6}|#[0-9A-Fa-f]{8}|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(?:,\s*(?:0|1|0?\.\d+)\s*)?\))$").unwrap();
    for legal in &LEGAL {
        let (manifest, raw) = load(legal.folder);
        let dir = package_dir(legal.folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{}", legal.folder);
        assert_eq!(manifest.check(Some(&dir), true), Ok(()), "{} with its icon", legal.folder);
        assert_eq!(manifest.id, format!("dev.pill.{}", legal.folder));
        assert!(manifest.built_in, "{}", legal.folder);
        assert_eq!((manifest.tier, manifest.license.as_str()), (IntegrationTier::OpenSourceCli, "MIT"), "{}", legal.folder);
        assert_eq!(raw["upstream_repo"], "https://github.com/pill-tech/pill-legal-cli", "{}", legal.folder);
        assert_eq!((manifest.category, manifest.subcategory.as_deref()), (IntegrationCategory::ResearchData, Some("papers_reports")), "{} sits beside CourtListener", legal.folder);
        assert_eq!(manifest.binary_name.as_deref(), Some("pill-legal"), "{}", legal.folder);

        let svg = std::fs::read_to_string(dir.join("icon.svg")).unwrap();
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\""), "{}", legal.folder);
        assert!(paint.captures_iter(&svg).any(|found| &found[2] != "none"), "{}: drawn in some colour", legal.folder);
        for found in paint.captures_iter(&svg) {
            assert!(safe.is_match(&found[2]), "{}: {}", legal.folder, &found[0]);
        }
        for banned in ["<script", "href", "url(", "var(", "<image", "<use", "<foreignObject", "<style", "<!--", "&", " on"] {
            assert!(!svg.contains(banned), "{}: {banned:?}", legal.folder);
        }

        let audit = std::fs::read_to_string(dir.join("AUDIT.md")).unwrap();
        assert!(!audit.contains("_PENDING"), "{}: a placeholder", legal.folder);
        for needle in ["0.1.0", "MIT", "https://github.com/pill-tech/pill-legal-cli", "c6bfe07495a5b5851b902a13c7b867848c79d844", "420533a83389e7d0a5637fd7393a40db7b708cdd", "50469160959", "50469385402", "29969809", "Private Vulnerability Reporting"] {
            assert!(audit.contains(needle), "{}: AUDIT.md names {needle}", legal.folder);
        }
        for (_, _, sha) in ASSETS {
            assert!(audit.contains(sha), "{}: AUDIT.md repeats {sha}", legal.folder);
        }
        for host in legal.hosts {
            assert!(audit.contains(&format!("`{host}`")), "{}: AUDIT.md names {host}", legal.folder);
        }
    }
}

#[test]
fn every_one_pins_the_same_audited_release() {
    let (first, _) = load(LEGAL[0].folder);
    for legal in &LEGAL {
        let (manifest, raw) = load(legal.folder);
        let spec = manifest.install.as_ref().expect("an install");
        assert_eq!(manifest.install, first.install, "{}: built-ins sharing pill-legal pin one install", legal.folder);
        assert_eq!(spec.strategy, InstallStrategy::GithubRelease);
        assert_eq!(spec.version.as_deref(), Some("0.1.0"));
        assert_eq!(raw["install"]["no_auto_update"], true, "{}", legal.folder);
        assert_eq!(raw["install"]["asset_pattern"], "pill-legal/pill-legal", "{}", legal.folder);
        assert_eq!(raw["install"]["asset_patterns"], serde_json::json!({ "windows_x86_64": "pill-legal/pill-legal.exe" }), "{}", legal.folder);
        assert_eq!(spec.download_urls.len(), 5, "{}", legal.folder);
        assert_eq!(spec.sha256.len(), 5, "{}", legal.folder);
        for (target, asset, sha) in ASSETS {
            let url = format!("{RELEASE}{asset}");
            assert_eq!(spec.download_urls.get(&target), Some(&url), "{} {target:?}", legal.folder);
            assert_eq!(spec.sha256.get(&target).map(String::as_str), Some(sha), "{} {target:?}", legal.folder);
            let program = if target == PlatformTarget::WindowsX86_64 { "pill-legal/pill-legal.exe" } else { "pill-legal/pill-legal" };
            let expected = InstallPlan::Download { url: url.clone(), sha256: sha.to_owned(), version: "0.1.0".to_owned(), asset_pattern: Some(program.to_owned()) };
            assert_eq!(build_package_install_argv(spec, target, Path::new("/install")).unwrap(), expected, "{} {target:?}", legal.folder);
            assert_eq!(build_manifest_install_plan(&manifest, target, Path::new("/install"), true).unwrap(), expected, "{} {target:?}", legal.folder);
        }
    }
}

#[test]
fn each_runs_its_own_group_read_only_on_any_node() {
    for legal in &LEGAL {
        let (manifest, raw) = load(legal.folder);
        let runtime = &manifest.runtime;
        assert_eq!(runtime.mode, RuntimeMode::Cli, "{}", legal.folder);
        assert_eq!(runtime.command.as_deref(), Some("pill-legal"), "{}", legal.folder);
        assert_eq!(runtime.args, words(&[legal.group]), "{}: its one command group", legal.folder);
        assert_eq!(runtime.capability_tiers, vec![CapabilityTier::ReadOnly], "{}", legal.folder);
        assert_eq!(runtime.execution_locality, ExecutionLocality::AnyNode, "{}", legal.folder);
        assert_eq!(runtime.os_support, vec![OsKind::Macos, OsKind::Linux, OsKind::Windows], "{}", legal.folder);
        assert!(runtime.env_overrides.is_empty(), "{}", legal.folder);
        assert_ne!(runtime.proxy_allowed, Some(true), "{}: never opted in for other machines", legal.folder);
        assert!(runtime.blocked_subcommands.is_empty() && runtime.blocked_flags.is_empty(), "{}: the allowlist holds it", legal.folder);
        let levels = runtime.tier_subcommands.as_ref().expect("a Read-only allowlist");
        let allowed: Vec<Vec<String>> = legal.reads.iter().map(|word| words(&[word])).collect();
        assert_eq!(levels.read_only.as_ref(), Some(&allowed), "{}", legal.folder);
        assert!(levels.standard.is_none() && levels.admin.is_none(), "{}", legal.folder);
        assert_eq!(raw["runtime"]["tier_subcommands"].as_object().map(|levels| levels.len()), Some(1), "{}", legal.folder);

        assert_eq!(manifest.auth.flow, Some(AuthFlow::None), "{}", legal.folder);
        assert!(manifest.auth.secrets.is_empty() && manifest.auth.fields.is_empty(), "{}", legal.folder);
        let profiles = manifest.profile_spec();
        assert_eq!((profiles.isolation, profiles.multi_profile), (ProfileIsolationStrategy::XdgEnv, false), "{}", legal.folder);

        assert_eq!(manifest.permissions.network, words(legal.hosts), "{}: exactly its group's hosts", legal.folder);
    }
}

#[test]
fn read_only_runs_its_commands_and_refuses_everything_else() {
    for legal in &LEGAL {
        let (manifest, _) = load(legal.folder);
        let runs = |argv: &[&str]| reads(&manifest, &words(argv));
        for command in legal.reads {
            assert!(runs(&[command, "x"]), "{}: {command} runs", legal.folder);
            assert!(runs(&[command, "--limit=5", "x"]), "{}: {command} with a flag after it runs", legal.folder);
            assert!(!runs(&[&command.to_uppercase(), "x"]), "{}: commands are matched as written", legal.folder);
        }
        // Nothing past its own commands: empty calls, the global switches,
        // help, another group's words and made-up commands.
        let mut refused: Vec<Vec<&str>> = vec![vec![], vec!["--help"], vec!["-h"], vec!["help"], vec!["--version"], vec!["-v"], vec!["version"], vec!["--", "lookup"], vec!["sync"], vec!["delete", "x"], vec!["serve"]];
        for group in GROUPS {
            refused.push(vec![group, legal.reads[0]]);
        }
        for command in ["lookup", "search", "economies", "score", "celex", "get", "list", "contents", "article"] {
            if !legal.reads.contains(&command) {
                refused.push(vec![command, "x"]);
            }
        }
        for argv in &refused {
            assert!(!runs(argv), "{}: Read-only refuses {argv:?}", legal.folder);
        }
        // A flag whose value stands apart before the command is never read
        // past: the command must come first (or after `--flag=value`).
        assert!(!runs(&["--country", "de", legal.reads[0]]), "{}", legal.folder);
    }
}

#[test]
fn quick_examples_are_the_programs_own_calls_and_each_runs_read_only() {
    for legal in &LEGAL {
        let (manifest, _) = load(legal.folder);
        let examples = &manifest.agent_hints.quick_examples;
        assert!(!examples.is_empty(), "{}", legal.folder);
        let mut used = BTreeSet::new();
        for example in examples {
            let argv = split(example);
            assert_eq!(argv.get(..2), Some(&words(&["pill-legal", legal.group])[..]), "{}: {example} is `pill-legal {} ...`", legal.folder, legal.group);
            let caller = &argv[2..];
            assert!(reads(&manifest, caller), "{}: {example} runs at Read-only", legal.folder);
            used.insert(caller[0].clone());
        }
        let all: BTreeSet<String> = legal.reads.iter().map(|word| (*word).to_owned()).collect();
        assert_eq!(used, all, "{}: an example for each Read-only command", legal.folder);
    }
    // The quoting the examples use reads as one word.
    assert_eq!(split("pill-legal eu-national get --country de gg --section \"Art 1\""), words(&["pill-legal", "eu-national", "get", "--country", "de", "gg", "--section", "Art 1"]));
}

#[test]
fn each_says_when_to_use_it_apart_from_courtlistener_and_the_others() {
    let (court, _) = load("courtlistener");
    let mut names: BTreeMap<String, &str> = BTreeMap::from([(court.display().to_lowercase(), "courtlistener")]);
    let mut aliases: BTreeMap<String, &str> = court.aliases.iter().map(|alias| (alias.to_lowercase(), "courtlistener")).collect();
    let mut groups = BTreeSet::new();
    for legal in &LEGAL {
        let (manifest, _) = load(legal.folder);
        let hints = &manifest.agent_hints;
        let when = hints.recommend_when.as_deref().expect("recommend_when");
        // CourtListener is named only in a "Not"/"Never" clause, and no
        // clause the hub matches carries an exclusion inside it.
        for clause in clauses(when) {
            if negative(&clause) {
                continue;
            }
            let lower = format!(" {} ", clause.to_lowercase());
            assert!(!lower.contains("courtlistener"), "{}: names CourtListener in a clause the hub matches: {clause:?}", legal.folder);
            for word in [" not ", " never ", " no "] {
                assert!(!lower.contains(word), "{}: an exclusion ({word:?}) inside a clause the hub matches: {clause:?}", legal.folder);
            }
        }
        assert!(clauses(when).iter().any(|clause| negative(clause) && clause.contains("CourtListener")), "{}: says US courts are CourtListener's", legal.folder);
        assert!(hints.summary_line.contains("read-only"), "{}", legal.folder);
        assert!(hints.capability_tags.len() >= 2, "{}", legal.folder);
        assert!(!hints.safety_notes.is_empty(), "{}", legal.folder);
        assert!(groups.insert(legal.group), "{}", legal.folder);
        if let Some(other) = names.insert(manifest.display().to_lowercase(), legal.folder) {
            panic!("{}: its name is also {other}'s", legal.folder);
        }
        for alias in &manifest.aliases {
            if let Some(other) = aliases.insert(alias.to_lowercase(), legal.folder) {
                panic!("{}: alias {alias} is also {other}'s", legal.folder);
            }
        }
    }
    // The boundaries each states, so no two are taken for one another.
    // Each boundary is a clause of its own that starts "Not" or "Never", so
    // the hub tells it to agents and never matches its words
    // (`pill_hub::integrations::fits_when`).
    let not_for = |folder: &str| -> Vec<String> { clauses(&load(folder).0.agent_hints.recommend_when.unwrap_or_default()).into_iter().filter(|clause| negative(clause)).collect() };
    let says = |folder: &str, words: &str| not_for(folder).iter().any(|clause| clause.contains(words));
    assert!(says("eur-lex", "European National Law"), "EU acts point at member states' own law");
    assert!(says("european-law", "EUR-Lex"), "national law points at EU acts");
    assert!(says("women-business-law", "Never statutory text or court records"), "WBL scores are indicators");
    assert!(says("australia-legislation", "Never state or territory law"), "Australia is federal only");
    assert!(says("canada-laws", "Not provincial law"), "Canada is federal only");
    assert!(says("uk-legislation", "Not EU law"), "the UK points at EU law");
    assert!(says("gleif", "Not laws or court records"), "LEIs are identity only");
    assert!(says("korea-law", "Not court decisions"), "Korea is statutes only");
    assert!(says("taiwan-laws", "Not local rules, court decisions"), "Taiwan is central law only");
    assert!(says("uruguay-impo", "Not search, site crawling"), "Uruguay is article lookup only");
    assert!(says("japan-laws", "Not court decisions"), "Japan is statutes only");
    assert!(GROUPS.iter().all(|group| groups.contains(group)), "every group has its built-in");
}
